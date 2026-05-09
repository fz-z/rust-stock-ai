//! 板块数据模块
//!
//! 对接东方财富免费板块 API（优先）和 Tushare 行业分类（fallback）。

use crate::data::DataError;
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

/// 板块基本信息
#[derive(Debug, Clone)]
pub struct SectorInfo {
    pub code: String,
    pub name: String,
}

/// 板块数据提供者 trait
#[async_trait]
pub trait SectorProvider: Send + Sync {
    /// 按板块名称或代码获取成分股代码列表
    async fn get_sector_stocks(&self, sector: &str) -> Result<Vec<String>, DataError>;
    fn name(&self) -> &str;
}

// ─── 东方财富实现 ───

const EM_SUGGEST_URL: &str = "https://searchadapter.eastmoney.com/api/suggest/get";
const EM_CLIST_URL: &str = "https://push2.eastmoney.com/api/qt/clist/get";

#[derive(Clone)]
pub struct EastMoneySectorProvider {
    client: Client,
}

impl EastMoneySectorProvider {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    /// 如果输入已经是 BK 代码，直接返回；否则返回 None（需要搜索）
    fn resolve_sector_code(&self, input: &str) -> Option<String> {
        let upper = input.to_uppercase();
        if upper.starts_with("BK") && upper.len() >= 5 {
            return Some(upper);
        }
        None
    }

    /// 通过 suggest API 搜索板块代码
    async fn search_sector_code(&self, keyword: &str) -> Result<Option<String>, DataError> {
        let resp = self.client
            .get(EM_SUGGEST_URL)
            .query(&[
                ("type", "14"),
                ("input", keyword),
                ("token", "dongfangcaifu"),
            ])
            .header("Referer", "https://quote.eastmoney.com/")
            .header("User-Agent", "Mozilla/5.0")
            .send()
            .await?;

        #[derive(Deserialize)]
        struct SuggestResponse {
            #[serde(rename = "QuotationCodeTable")]
            quotation_code_table: Option<QuotationCodeTable>,
        }

        #[derive(Deserialize)]
        struct QuotationCodeTable {
            #[serde(rename = "Data")]
            data: Option<Vec<SuggestItem>>,
        }

        #[derive(Deserialize)]
        struct SuggestItem {
            #[serde(rename = "Code")]
            code: String,
            #[serde(rename = "Name")]
            name: String,
        }

        let result: SuggestResponse = resp.json().await?;
        if let Some(items) = result.quotation_code_table.and_then(|t| t.data) {
            for item in items {
                if item.code.starts_with("BK") {
                    return Ok(Some(item.code));
                }
            }
        }
        Ok(None)
    }

    /// 获取板块成分股
    async fn fetch_sector_stocks(&self, bk_code: &str) -> Result<Vec<String>, DataError> {
        #[derive(Deserialize)]
        struct CListResponse {
            data: Option<CListData>,
        }

        #[derive(Deserialize)]
        struct CListData {
            diff: Option<Vec<CListItem>>,
            total: Option<i64>,
        }

        #[derive(Deserialize)]
        struct CListItem {
            #[serde(rename = "f12")]
            code: String,
        }

        // 先获取总数
        let resp: CListResponse = self.client
            .get(EM_CLIST_URL)
            .query(&[
                ("fid", "f3"),
                ("po", "1"),
                ("pz", "10"),
                ("pn", "1"),
                ("np", "1"),
                ("fltt", "2"),
                ("invt", "2"),
                ("fs", &format!("b:{}", bk_code)),
                ("fields", "f12"),
            ])
            .header("Referer", "https://quote.eastmoney.com/")
            .header("User-Agent", "Mozilla/5.0")
            .send()
            .await?
            .json()
            .await?;

        let total = resp.data.as_ref().and_then(|d| d.total).unwrap_or(0);
        if total == 0 {
            return Ok(vec![]);
        }

        // 一次拉取全部
        let resp: CListResponse = self.client
            .get(EM_CLIST_URL)
            .query(&[
                ("fid", "f3"),
                ("po", "1"),
                ("pz", &total.to_string()),
                ("pn", "1"),
                ("np", "1"),
                ("fltt", "2"),
                ("invt", "2"),
                ("fs", &format!("b:{}", bk_code)),
                ("fields", "f12"),
            ])
            .header("Referer", "https://quote.eastmoney.com/")
            .header("User-Agent", "Mozilla/5.0")
            .send()
            .await?
            .json()
            .await?;

        let stocks: Vec<String> = resp.data
            .and_then(|d| d.diff)
            .unwrap_or_default()
            .into_iter()
            .map(|item| item.code)
            .collect();

        Ok(stocks)
    }
}

#[async_trait]
impl SectorProvider for EastMoneySectorProvider {
    async fn get_sector_stocks(&self, sector: &str) -> Result<Vec<String>, DataError> {
        let bk_code = if let Some(code) = self.resolve_sector_code(sector) {
            code
        } else {
            match self.search_sector_code(sector).await? {
                Some(code) => code,
                None => {
                    return Err(DataError::ParseError(
                        format!("未找到板块: {}", sector)
                    ));
                }
            }
        };

        self.fetch_sector_stocks(&bk_code).await
    }

    fn name(&self) -> &str {
        "EastMoney"
    }
}

// ─── Tushare 实现 ───

const TUSHARE_URL: &str = "http://api.tushare.pro";

#[derive(Clone)]
pub struct TushareSectorProvider {
    client: Client,
    token: Option<String>,
}

#[derive(Serialize)]
struct TushareRequest<'a> {
    api_name: &'a str,
    token: &'a str,
    params: serde_json::Value,
    fields: &'a str,
}

#[derive(Deserialize)]
struct TushareResponse {
    code: i32,
    msg: Option<String>,
    data: Option<TushareData>,
}

#[derive(Deserialize)]
struct TushareData {
    fields: Vec<String>,
    items: Vec<Vec<serde_json::Value>>,
}

impl TushareSectorProvider {
    pub fn new(client: Client) -> Self {
        let token = std::env::var("TUSHARE_TOKEN").ok();
        if token.is_some() {
            tracing::info!("Tushare Sector: Token 已配置");
        } else {
            tracing::warn!("Tushare Sector: 未配置 TUSHARE_TOKEN，将跳过");
        }
        Self { client, token }
    }
}

#[async_trait]
impl SectorProvider for TushareSectorProvider {
    async fn get_sector_stocks(&self, sector: &str) -> Result<Vec<String>, DataError> {
        let token = self.token.as_ref().ok_or_else(|| {
            DataError::SourceUnavailable("未配置 TUSHARE_TOKEN".to_string())
        })?;

        let request = TushareRequest {
            api_name: "concept_detail",
            token,
            params: serde_json::json!({"concept_name": sector}),
            fields: "ts_code",
        };

        let resp: TushareResponse = self.client
            .post(TUSHARE_URL)
            .json(&request)
            .send()
            .await?
            .json()
            .await?;

        if resp.code != 0 {
            return Err(DataError::SourceUnavailable(format!(
                "Tushare 错误: {}",
                resp.msg.unwrap_or_default()
            )));
        }

        let data = resp.data.ok_or_else(|| {
            DataError::ParseError("Tushare: 空数据".to_string())
        })?;

        let ts_col = data.fields.iter().position(|f| f == "ts_code");
        let stocks: Vec<String> = data.items.iter().filter_map(|item| {
            ts_col.and_then(|col| item.get(col)).map(|v| {
                let s = v.as_str().unwrap_or("");
                s.split('.').next().unwrap_or(s).to_string()
            })
        }).collect();

        Ok(stocks)
    }

    fn name(&self) -> &str {
        "Tushare"
    }
}

/// 多数据源板块提供者（EastMoney → Tushare fallback）
pub struct MultiSectorProvider {
    providers: Vec<Box<dyn SectorProvider>>,
}

impl MultiSectorProvider {
    pub fn new(client: Client) -> Self {
        let providers: Vec<Box<dyn SectorProvider>> = vec![
            Box::new(EastMoneySectorProvider::new(client.clone())),
            Box::new(TushareSectorProvider::new(client.clone())),
        ];
        Self { providers }
    }

    /// 获取板块成分股，fallback 模式
    pub async fn get_sector_stocks(&self, sector: &str) -> Result<Vec<String>, DataError> {
        for provider in &self.providers {
            match provider.get_sector_stocks(sector).await {
                Ok(stocks) if !stocks.is_empty() => {
                    tracing::info!("[{}] 获取板块成分股成功: {} ({})",
                        provider.name(), sector, stocks.len());
                    return Ok(stocks);
                }
                Ok(_) => {
                    tracing::warn!("[{}] 板块 {} 无成分股", provider.name(), sector);
                }
                Err(e) => {
                    tracing::warn!("[{}] 获取板块失败: {} - {}", provider.name(), sector, e);
                }
            }
        }
        Err(DataError::SourceUnavailable(format!("所有数据源都无法获取板块: {}", sector)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_sector_code() {
        let provider = EastMoneySectorProvider::new(Client::new());
        assert_eq!(provider.resolve_sector_code("BK0477"), Some("BK0477".into()));
        assert_eq!(provider.resolve_sector_code("bk0477"), Some("BK0477".into()));
        assert_eq!(provider.resolve_sector_code("白酒"), None);
        assert_eq!(provider.resolve_sector_code("600519"), None);
    }
}

//! Tushare 数据源
//!
//! Tushare Pro API，需配置 TUSHARE_TOKEN 环境变量。
//! 注册获取 token: https://tushare.pro

use crate::data::{DataError, DataProvider, KLine, Market, Quote, StockInfo};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

const TUSHARE_URL: &str = "http://api.tushare.pro";

#[derive(Clone)]
pub struct TushareProvider {
    client: Client,
    token: Option<String>,
}

impl TushareProvider {
    pub fn new(client: Client) -> Self {
        let token = std::env::var("TUSHARE_TOKEN").ok();
        if token.is_some() {
            tracing::info!("Tushare: Token 已配置");
        } else {
            tracing::warn!("Tushare: 未配置 TUSHARE_TOKEN，将跳过");
        }
        Self { client, token }
    }

    fn has_token(&self) -> bool {
        self.token.is_some()
    }

    /// 从 items 行中按字段名取值
    fn value<'a>(fields: &[String], item: &'a [Option<serde_json::Value>], name: &str) -> Option<&'a serde_json::Value> {
        let col = fields.iter().position(|f| f == name)?;
        item.get(col)?.as_ref()
    }

    /// 提取 f64 值
    fn f64_val(fields: &[String], item: &[Option<serde_json::Value>], name: &str) -> Option<f64> {
        Self::value(fields, item, name)?.as_f64()
    }

    /// 提取字符串值
    fn str_val<'a>(fields: &[String], item: &'a [Option<serde_json::Value>], name: &str) -> Option<&'a str> {
        Self::value(fields, item, name)?.as_str()
    }

    /// 股票代码 → Tushare ts_code 格式
    fn to_ts_code(&self, code: &str) -> Result<String, DataError> {
        let code = code.to_uppercase();

        if code.contains('.') {
            return Ok(code);
        }

        if let Some(stripped) = code.strip_prefix("SH") {
            return Ok(format!("{}.SH", stripped));
        }
        if let Some(stripped) = code.strip_prefix("SZ") {
            return Ok(format!("{}.SZ", stripped));
        }
        if let Some(stripped) = code.strip_prefix("HK") {
            return Ok(format!("{}.HK", stripped));
        }

        let market = Market::from_code(&code).ok_or_else(|| {
            DataError::UnsupportedMarket(format!("无法识别市场: {}", code))
        })?;

        match market {
            Market::A if code.starts_with('6') => Ok(format!("{}.SH", code)),
            Market::A => Ok(format!("{}.SZ", code)),
            Market::HK => Ok(format!("{}.HK", code)),
            Market::US => Err(DataError::UnsupportedMarket("Tushare 不支持美股".to_string())),
        }
    }
}

// ─── Tushare API 通用请求/响应 ───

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
    items: Vec<Vec<Option<serde_json::Value>>>,
}

impl TushareProvider {
    async fn call_api(
        &self,
        api_name: &str,
        params: serde_json::Value,
        fields: &str,
    ) -> Result<TushareData, DataError> {
        let token = self
            .token
            .as_ref()
            .ok_or_else(|| DataError::SourceUnavailable("未配置 TUSHARE_TOKEN".to_string()))?;

        let request = TushareRequest {
            api_name,
            token,
            params,
            fields,
        };

        let response = self.client.post(TUSHARE_URL).json(&request).send().await?;

        let resp: TushareResponse = response.json().await?;

        if resp.code != 0 {
            let msg = resp.msg.unwrap_or_else(|| "未知错误".to_string());
            return Err(DataError::SourceUnavailable(format!(
                "Tushare 错误: {}",
                msg
            )));
        }

        resp.data
            .ok_or_else(|| DataError::ParseError("Tushare 返回空数据".to_string()))
    }
}

#[async_trait]
impl DataProvider for TushareProvider {
    async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>, DataError> {
        if !self.has_token() {
            return Err(DataError::SourceUnavailable("Tushare token 未配置".to_string()));
        }

        let ts_code = self.to_ts_code(code).map_err(|_| {
            DataError::UnsupportedMarket(format!("Tushare 不支持的代码: {}", code))
        })?;

        let end_date = chrono::Local::now().format("%Y%m%d").to_string();
        let start_date = (chrono::Local::now() - chrono::Duration::days(days as i64 + 5))
            .format("%Y%m%d")
            .to_string();

        let data = self
            .call_api(
                "daily",
                serde_json::json!({"ts_code": ts_code, "start_date": start_date, "end_date": end_date}),
                "trade_date,open,high,low,close,vol,amount",
            )
            .await?;

        let klines: Vec<KLine> = data
            .items
            .iter()
            .map(|item| {
                let get = |name| Self::f64_val(&data.fields, item, name);
                KLine {
                    code: code.to_string(),
                    date: Self::str_val(&data.fields, item, "trade_date")
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                    open: get("open").unwrap_or(0.0),
                    high: get("high").unwrap_or(0.0),
                    low: get("low").unwrap_or(0.0),
                    close: get("close").unwrap_or(0.0),
                    volume: get("vol").unwrap_or(0.0),
                    amount: get("amount"),
                }
            })
            .collect();

        Ok(klines)
    }

    async fn get_quote(&self, code: &str) -> Result<Quote, DataError> {
        if !self.has_token() {
            return Err(DataError::SourceUnavailable("Tushare token 未配置".to_string()));
        }

        let ts_code = self.to_ts_code(code).map_err(|_| {
            DataError::UnsupportedMarket(format!("Tushare 不支持的代码: {}", code))
        })?;

        let end_date = chrono::Local::now().format("%Y%m%d").to_string();
        let start_date = (chrono::Local::now() - chrono::Duration::days(3))
            .format("%Y%m%d")
            .to_string();

        let data = self
            .call_api(
                "daily",
                serde_json::json!({"ts_code": ts_code, "start_date": start_date, "end_date": end_date}),
                "trade_date,open,high,low,close,pre_close,change,pct_chg,vol,amount,ts_code",
            )
            .await?;

        let item = data.items.first().ok_or_else(|| {
            DataError::ParseError("Tushare: 无行情数据".to_string())
        })?;

        let get = |name| Self::f64_val(&data.fields, item, name);

        Ok(Quote {
            code: code.to_string(),
            name: Self::str_val(&data.fields, item, "ts_code")
                .map(|s| s.to_string())
                .unwrap_or_else(|| code.to_string()),
            price: get("close").unwrap_or(0.0),
            change: get("change").unwrap_or(0.0),
            change_percent: get("pct_chg").unwrap_or(0.0),
            volume: get("vol").unwrap_or(0.0),
            amount: get("amount").unwrap_or(0.0),
            high: get("high").unwrap_or(0.0),
            low: get("low").unwrap_or(0.0),
            open: get("open").unwrap_or(0.0),
            prev_close: get("pre_close").unwrap_or(0.0),
        })
    }

    async fn get_stock_info(&self, code: &str) -> Result<StockInfo, DataError> {
        if !self.has_token() {
            return Err(DataError::SourceUnavailable("Tushare token 未配置".to_string()));
        }

        let ts_code = self.to_ts_code(code).map_err(|_| {
            DataError::SourceUnavailable(format!("Tushare 不支持的代码: {}", code))
        })?;

        let data = self
            .call_api(
                "stock_basic",
                serde_json::json!({"ts_code": ts_code}),
                "ts_code,name,list_date",
            )
            .await?;

        let item = data.items.first().ok_or_else(|| {
            DataError::ParseError("Tushare: 未找到股票信息".to_string())
        })?;

        let name = Self::str_val(&data.fields, item, "name")
            .map(|s| s.to_string())
            .unwrap_or_else(|| code.to_string());

        let list_date = Self::str_val(&data.fields, item, "list_date")
            .map(|s| s.to_string());

        let market = Market::from_code(code).unwrap_or(Market::A);

        Ok(StockInfo { code: code.to_string(), name, market, list_date })
    }

    fn name(&self) -> &str {
        "Tushare"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_to_ts_code() {
        let provider = TushareProvider::new(Client::new());

        assert_eq!(provider.to_ts_code("600519").unwrap(), "600519.SH");
        assert_eq!(provider.to_ts_code("000001").unwrap(), "000001.SZ");
        assert_eq!(provider.to_ts_code("SH600519").unwrap(), "600519.SH");
        assert_eq!(provider.to_ts_code("SZ000001").unwrap(), "000001.SZ");
        assert_eq!(provider.to_ts_code("hk00700").unwrap(), "00700.HK");
    }

    #[test]
    fn test_to_ts_code_us_rejected() {
        let provider = TushareProvider::new(Client::new());
        assert!(provider.to_ts_code("AAPL").is_err());
    }
}

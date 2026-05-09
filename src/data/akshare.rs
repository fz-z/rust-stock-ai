//! AkShare 数据源
//!
//! 通过雪球 API 获取 A 股实时行情和 K 线数据

use crate::data::{DataError, DataProvider, KLine, Market, Quote, StockInfo};
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

/// AkShare HTTP API 基础 URL
const AKSHARE_BASE_URL: &str = "https://stock.xueqiu.com";

#[derive(Clone)]
pub struct AkShareProvider {
    client: Client,
}

impl AkShareProvider {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    /// 解析股票代码为雪球格式
    fn parse_code(&self, code: &str) -> String {
        let code = code.to_uppercase();

        // 已经是雪球格式
        if code.starts_with("SH") || code.starts_with("SZ") {
            return code;
        }

        // A股 6位数字
        if code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()) {
            return if &code[0..1] == "6" {
                format!("SH{}", code)
            } else {
                format!("SZ{}", code)
            };
        }

        // 港股 hk 开头
        if code.starts_with("HK") {
            return code;
        }

        // 美股直接返回
        code
    }

    /// 获取A股实时行情
    async fn get_quote_a(&self, code: &str) -> Result<Quote, DataError> {
        let xq_code = self.parse_code(code);

        let url = format!("{}/v5/stock/realtime/quotec.json", AKSHARE_BASE_URL);
        let response = self.client
            .get(&url)
            .query(&[("symbol", &xq_code)])
            .header("Cookie", "xq_a_token=test")
            .send()
            .await?;

        #[derive(Deserialize)]
        struct XueqiuResponse {
            data: Option<Vec<XueqiuQuote>>,
        }

        #[derive(Deserialize)]
        struct XueqiuQuote {
            name: String,
            current: f64,
            chg: f64,
            percent: f64,
            volume: f64,
            amount: f64,
            high: f64,
            low: f64,
            open: f64,
            close: f64,
        }

        let resp: XueqiuResponse = response.json().await?;

        if let Some(data) = resp.data {
            if let Some(quote) = data.into_iter().next() {
                return Ok(Quote {
                    code: code.to_string(),
                    name: quote.name,
                    price: quote.current,
                    change: quote.chg,
                    change_percent: quote.percent,
                    volume: quote.volume,
                    amount: quote.amount,
                    high: quote.high,
                    low: quote.low,
                    open: quote.open,
                    prev_close: quote.close,
                });
            }
        }

        Err(DataError::ParseError("未找到股票数据".to_string()))
    }
}

#[async_trait]
impl DataProvider for AkShareProvider {
    async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>, DataError> {
        // AkShare 没有直接的 HTTP API，这里用示例数据
        // 实际可以用 tushare 或其他有公开 API 的数据源
        tracing::info!("AkShare: 获取K线 {} ({} days)", code, days);

        // 返回空数据，实际实现需要对接其他API
        Ok(vec![])
    }

    async fn get_quote(&self, code: &str) -> Result<Quote, DataError> {
        let market = Market::from_code(code);

        match market {
            Some(Market::A) => self.get_quote_a(code).await,
            Some(Market::HK) | Some(Market::US) => {
                // AkShare 主要支持A股，港股美股返回错误让下一个 provider 尝试
                Err(DataError::UnsupportedMarket(format!(
                    "AkShare 不支持 {} 市场",
                    code
                )))
            }
            None => Err(DataError::UnsupportedMarket(format!("无法识别市场: {}", code))),
        }
    }

    async fn get_stock_info(&self, code: &str) -> Result<StockInfo, DataError> {
        let market = Market::from_code(code).ok_or_else(|| {
            DataError::UnsupportedMarket(format!("无法识别市场: {}", code))
        })?;

        // 简化实现
        Ok(StockInfo {
            code: code.to_string(),
            name: code.to_string(),
            market,
            list_date: None,
        })
    }

    fn name(&self) -> &str {
        "AkShare"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_code() {
        let provider = AkShareProvider::new(Client::new());

        assert_eq!(provider.parse_code("600519"), "SH600519");
        assert_eq!(provider.parse_code("000001"), "SZ000001");
        assert_eq!(provider.parse_code("SH600519"), "SH600519");
        assert_eq!(provider.parse_code("AAPL"), "AAPL");
    }
}
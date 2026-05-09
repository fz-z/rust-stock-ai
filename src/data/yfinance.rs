//! YFinance 数据源
//!
//! Yahoo Finance API 获取美股/港股数据

use crate::data::{DataError, DataProvider, KLine, Market, Quote, StockInfo};
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

const YFINANCE_BASE_URL: &str = "https://query1.finance.yahoo.com";

#[derive(Clone)]
pub struct YFinanceProvider {
    client: Client,
}

impl YFinanceProvider {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    /// 解析股票代码为 Yahoo Finance 格式
    fn parse_code(&self, code: &str) -> String {
        let code = code.to_uppercase();

        // 已经是完整格式
        if code.contains('.') {
            return code;
        }

        let market = Market::from_code(&code);

        match market {
            Some(Market::A) => {
                // A股: 000001.SZ, 600519.SH
                if code.starts_with("SH") || code.starts_with("SZ") {
                    code
                } else if code.len() == 6 {
                    // 根据首字母判断
                    if code.starts_with('6') {
                        format!("{}.SH", code)
                    } else {
                        format!("{}.SZ", code)
                    }
                } else {
                    code
                }
            }
            Some(Market::HK) => {
                // 港股: 00700.HK
                if let Some(stripped) = code.strip_prefix("HK") {
                    format!("{}.HK", stripped)
                } else {
                    format!("{}.HK", code)
                }
            }
            Some(Market::US) => {
                // 美股直接返回
                code
            }
            None => code,
        }
    }

    /// 获取实时行情
    async fn get_quote_internal(&self, code: &str) -> Result<Quote, DataError> {
        let yf_code = self.parse_code(code);

        let url = format!("{}/v8/finance/chart/{}", YFINANCE_BASE_URL, yf_code);

        let response = self.client
            .get(&url)
            .query(&[
                ("interval", "1d"),
                ("range", "1d"),
                ("includePrePost", "false"),
            ])
            .header("User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36")
            .send()
            .await?;

        #[derive(Deserialize)]
        struct YahooResponse {
            chart: Option<ChartResult>,
        }

        #[derive(Deserialize)]
        struct ChartResult {
            result: Option<Vec<ChartData>>,
            error: Option<ChartError>,
        }

        #[derive(Deserialize)]
        struct ChartError {
            code: String,
            description: String,
        }

        #[derive(Deserialize)]
        struct ChartData {
            meta: Option<QuoteMeta>,
        }

        #[derive(Deserialize)]
        struct QuoteMeta {
            #[serde(rename = "regularMarketPrice")]
            price: f64,
            #[serde(rename = "regularMarketChange")]
            change: f64,
            #[serde(rename = "regularMarketChangePercent")]
            change_percent: f64,
            #[serde(rename = "regularMarketVolume")]
            volume: f64,
            #[serde(rename = "regularMarketDayHigh")]
            high: f64,
            #[serde(rename = "regularMarketDayLow")]
            low: f64,
            #[serde(rename = "regularMarketOpen")]
            open: f64,
            #[serde(rename = "previousClose")]
            prev_close: f64,
            #[serde(rename = "shortName")]
            short_name: Option<String>,
        }

        let resp: YahooResponse = response.json().await?;

        let chart = resp.chart.ok_or_else(|| {
            DataError::ParseError("Invalid Yahoo response: missing chart".to_string())
        })?;

        if let Some(error) = chart.error {
            return Err(DataError::ParseError(format!(
                "Yahoo API error: {} - {}",
                error.code, error.description
            )));
        }

        let results = chart.result.ok_or_else(|| {
            DataError::ParseError("Invalid Yahoo response: missing result".to_string())
        })?;

        let data = results.into_iter().next().ok_or_else(|| {
            DataError::ParseError("Invalid Yahoo response: no data".to_string())
        })?;

        let meta = data.meta.ok_or_else(|| {
            DataError::ParseError("Invalid Yahoo response: missing meta".to_string())
        })?;

        Ok(Quote {
            code: code.to_string(),
            name: meta.short_name.unwrap_or_else(|| code.to_string()),
            price: meta.price,
            change: meta.change,
            change_percent: meta.change_percent,
            volume: meta.volume,
            amount: 0.0, // Yahoo API 不直接提供 amount
            high: meta.high,
            low: meta.low,
            open: meta.open,
            prev_close: meta.prev_close,
        })
    }
}

#[async_trait]
impl DataProvider for YFinanceProvider {
    async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>, DataError> {
        let yf_code = self.parse_code(code);

        let url = format!("{}/v8/finance/chart/{}", YFINANCE_BASE_URL, yf_code);

        let response = self.client
            .get(&url)
            .query(&[
                ("interval", "1d"),
                ("range", &format!("{}d", days)),
                ("includePrePost", "false"),
            ])
            .header("User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36")
            .send()
            .await?;

        #[derive(Deserialize)]
        struct YahooResponse {
            chart: Option<ChartResult>,
        }

        #[derive(Deserialize)]
        struct ChartResult {
            result: Option<Vec<ChartData>>,
            error: Option<ChartError>,
        }

        #[derive(Deserialize)]
        struct ChartError {
            code: String,
            description: String,
        }

        #[derive(Deserialize)]
        struct ChartData {
            timestamp: Option<Vec<i64>>,
            indicators: Option<Indicators>,
        }

        #[derive(Deserialize)]
        struct Indicators {
            quote: Option<Vec<QuoteData>>,
        }

        #[derive(Deserialize)]
        struct QuoteData {
            volume: Option<Vec<Option<f64>>>,
            close: Option<Vec<Option<f64>>>,
            open: Option<Vec<Option<f64>>>,
            high: Option<Vec<Option<f64>>>,
            low: Option<Vec<Option<f64>>>,
        }

        let resp: YahooResponse = response.json().await?;

        let chart = resp.chart.ok_or_else(|| {
            DataError::ParseError("Invalid Yahoo response".to_string())
        })?;

        // 处理错误
        if let Some(error) = chart.error {
            return Err(DataError::ParseError(format!(
                "Yahoo API error: {} - {}",
                error.code, error.description
            )));
        }

        let results = chart.result.unwrap_or_default();

        // 尝试找到第一个有效数据
        let data = match results.into_iter().find(|d| d.timestamp.is_some()) {
            Some(d) => d,
            None => return Ok(vec![]),
        };

        let timestamps = data.timestamp.unwrap_or_default();
        let quote = data.indicators.and_then(|q| q.quote).and_then(|q| q.into_iter().next());

        if let Some(q) = quote {
            let opens = q.open.unwrap_or_default();
            let highs = q.high.unwrap_or_default();
            let lows = q.low.unwrap_or_default();
            let closes = q.close.unwrap_or_default();
            let volumes = q.volume.unwrap_or_default();

            let mut klines = Vec::new();

            for (i, ts) in timestamps.iter().enumerate() {
                let date = chrono::DateTime::from_timestamp(*ts, 0)
                    .map(|dt| dt.format("%Y-%m-%d").to_string())
                    .unwrap_or_else(|| "".to_string());

                klines.push(KLine {
                    code: code.to_string(),
                    date,
                    open: opens.get(i).and_then(|v| *v).unwrap_or(0.0),
                    high: highs.get(i).and_then(|v| *v).unwrap_or(0.0),
                    low: lows.get(i).and_then(|v| *v).unwrap_or(0.0),
                    close: closes.get(i).and_then(|v| *v).unwrap_or(0.0),
                    volume: volumes.get(i).and_then(|v| *v).unwrap_or(0.0),
                    amount: None,
                });
            }

            return Ok(klines);
        }

        Ok(vec![])
    }

    async fn get_quote(&self, code: &str) -> Result<Quote, DataError> {
        let market = Market::from_code(code);

        // YFinance 适合港股和美股
        match market {
            Some(Market::A) => {
                // A股让 AkShare 处理
                Err(DataError::UnsupportedMarket(
                    "YFinance 不推荐 A股".to_string(),
                ))
            }
            _ => self.get_quote_internal(code).await.map_err(|e| {
                tracing::warn!("[YFinance] 获取行情失败: {} - {}", code, e);
                DataError::SourceUnavailable(format!("YFinance: {}", e))
            }),
        }
    }

    async fn get_stock_info(&self, code: &str) -> Result<StockInfo, DataError> {
        let market = Market::from_code(code).ok_or_else(|| {
            DataError::UnsupportedMarket(format!("无法识别市场: {}", code))
        })?;

        Ok(StockInfo {
            code: code.to_string(),
            name: code.to_string(),
            market,
            list_date: None,
        })
    }

    fn name(&self) -> &str {
        "YFinance"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_code() {
        let provider = YFinanceProvider::new(Client::new());

        assert_eq!(provider.parse_code("600519"), "600519.SH");
        assert_eq!(provider.parse_code("000001"), "000001.SZ");
        assert_eq!(provider.parse_code("SH600519"), "SH600519");
        assert_eq!(provider.parse_code("00700"), "00700.HK");
        assert_eq!(provider.parse_code("hk00700"), "00700.HK");
        assert_eq!(provider.parse_code("AAPL"), "AAPL");
    }
}
//! TickFlow 数据源
//!
//! TickFlow A 股行情服务，提供实时行情、K 线和大盘指数数据。
//! 需配置 TICKFLOW_API_KEY 环境变量。注册获取: https://tickflow.org

use crate::data::{DataError, DataProvider, KLine, Market, Quote, StockInfo};
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

const TICKFLOW_BASE_URL: &str = "https://api.tickflow.org";

#[derive(Clone)]
pub struct TickFlowProvider {
    client: Client,
    api_key: Option<String>,
}

impl TickFlowProvider {
    pub fn new(client: Client) -> Self {
        let api_key = std::env::var("TICKFLOW_API_KEY").ok();
        if api_key.is_some() {
            tracing::info!("TickFlow: API Key 已配置");
        } else {
            tracing::warn!("TickFlow: 未配置 TICKFLOW_API_KEY，将跳过");
        }
        Self { client, api_key }
    }

    fn has_key(&self) -> bool { self.api_key.is_some() }

    /// 股票代码 → TickFlow symbol 格式 (600519.SH / 000001.SZ)
    fn to_symbol(&self, code: &str) -> Result<String, DataError> {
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
            Market::US => Err(DataError::UnsupportedMarket("TickFlow 目前不支持美股".to_string())),
        }
    }

    /// A 股主要大盘指数
    pub fn major_indices() -> Vec<(&'static str, &'static str)> {
        vec![
            ("000001.SH", "上证指数"),
            ("399001.SZ", "深证成指"),
            ("399006.SZ", "创业板指"),
            ("000688.SH", "科创50"),
            ("000016.SH", "上证50"),
            ("000300.SH", "沪深300"),
            ("399905.SZ", "中证500"),
        ]
    }

    fn api_key(&self) -> Result<&str, DataError> {
        self.api_key.as_deref().ok_or_else(|| {
            DataError::SourceUnavailable("未配置 TICKFLOW_API_KEY".to_string())
        })
    }
}

// ─── Quote API 响应 ───

#[derive(Deserialize)]
struct TfQuoteResponse {
    data: Vec<TfQuote>,
}

#[derive(Deserialize)]
struct TfQuote {
    symbol: String,
    name: Option<String>,
    last_price: Option<f64>,
    prev_close: Option<f64>,
    open: Option<f64>,
    high: Option<f64>,
    low: Option<f64>,
    volume: Option<f64>,
    amount: Option<f64>,
}

// ─── Kline API 响应 (compact columnar) ───

#[derive(Deserialize)]
struct TfKlineResponse {
    data: Option<TfKlineData>,
}

#[derive(Deserialize)]
struct TfKlineData {
    timestamp: Option<Vec<i64>>,
    open: Option<Vec<f64>>,
    high: Option<Vec<f64>>,
    low: Option<Vec<f64>>,
    close: Option<Vec<f64>>,
    volume: Option<Vec<f64>>,
    amount: Option<Vec<f64>>,
}

#[async_trait]
impl DataProvider for TickFlowProvider {
    async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>, DataError> {
        if !self.has_key() {
            return Err(DataError::SourceUnavailable("TickFlow API Key 未配置".to_string()));
        }

        let symbol = self.to_symbol(code).map_err(|_| {
            DataError::UnsupportedMarket(format!("TickFlow 不支持的代码: {}", code))
        })?;

        let key = self.api_key()?;
        let url = format!("{}/v1/klines", TICKFLOW_BASE_URL);

        let response = self.client
            .get(&url)
            .query(&[
                ("symbol", symbol.as_str()),
                ("period", "1d"),
                ("count", &days.to_string()),
                ("adjust", "forward"),
            ])
            .header("X-API-Key", key)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(DataError::SourceUnavailable(format!("TickFlow: {} - {}", status, text)));
        }

        let resp: TfKlineResponse = response.json().await?;
        let data = resp.data.unwrap_or(TfKlineData {
            timestamp: None, open: None, high: None, low: None,
            close: None, volume: None, amount: None,
        });

        let timestamps = data.timestamp.unwrap_or_default();
        let opens = data.open.unwrap_or_default();
        let highs = data.high.unwrap_or_default();
        let lows = data.low.unwrap_or_default();
        let closes = data.close.unwrap_or_default();
        let volumes = data.volume.unwrap_or_default();
        let amounts = data.amount.unwrap_or_default();

        let klines: Vec<KLine> = timestamps.iter()
            .enumerate()
            .map(|(i, ts)| {
                let date = chrono::DateTime::from_timestamp_millis(*ts)
                    .map(|dt| dt.format("%Y-%m-%d").to_string())
                    .unwrap_or_default();
                KLine {
                    code: code.to_string(),
                    date,
                    open: opens.get(i).copied().unwrap_or(0.0),
                    high: highs.get(i).copied().unwrap_or(0.0),
                    low: lows.get(i).copied().unwrap_or(0.0),
                    close: closes.get(i).copied().unwrap_or(0.0),
                    volume: volumes.get(i).copied().unwrap_or(0.0),
                    amount: amounts.get(i).copied(),
                }
            })
            .collect();

        Ok(klines)
    }

    async fn get_quote(&self, code: &str) -> Result<Quote, DataError> {
        if !self.has_key() {
            return Err(DataError::SourceUnavailable("TickFlow API Key 未配置".to_string()));
        }

        let symbol = self.to_symbol(code).map_err(|_| {
            DataError::UnsupportedMarket(format!("TickFlow 不支持的代码: {}", code))
        })?;

        let key = self.api_key()?;
        let url = format!("{}/v1/quotes", TICKFLOW_BASE_URL);

        let response = self.client
            .get(&url)
            .query(&[("symbols", &symbol)])
            .header("X-API-Key", key)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(DataError::SourceUnavailable(format!("TickFlow: {} - {}", status, text)));
        }

        let resp: TfQuoteResponse = response.json().await?;
        let q = resp.data.into_iter().next().ok_or_else(|| {
            DataError::ParseError("TickFlow: 无行情数据".to_string())
        })?;

        let price = q.last_price.unwrap_or(0.0);
        let prev_close = q.prev_close.unwrap_or(price);
        let change = price - prev_close;
        let change_percent = if prev_close != 0.0 { change / prev_close * 100.0 } else { 0.0 };

        Ok(Quote {
            code: code.to_string(),
            name: q.name.unwrap_or_else(|| code.to_string()),
            price,
            change,
            change_percent,
            volume: q.volume.unwrap_or(0.0),
            amount: q.amount.unwrap_or(0.0),
            high: q.high.unwrap_or(0.0),
            low: q.low.unwrap_or(0.0),
            open: q.open.unwrap_or(0.0),
            prev_close,
        })
    }

    async fn get_stock_info(&self, code: &str) -> Result<StockInfo, DataError> {
        let market = Market::from_code(code).unwrap_or(Market::A);
        Ok(StockInfo { code: code.to_string(), name: code.to_string(), market, list_date: None })
    }

    fn name(&self) -> &str { "TickFlow" }
}

// ─── 大盘指数行情 ───

/// 大盘指数概览
#[derive(Debug, Clone)]
pub struct IndexQuote {
    pub symbol: String,
    pub name: String,
    pub price: f64,
    pub change: f64,
    pub change_percent: f64,
}

impl TickFlowProvider {
    /// 获取主要大盘指数行情（分批，每批最多 5 个）
    pub async fn get_major_indices(&self) -> Result<Vec<IndexQuote>, DataError> {
        if !self.has_key() {
            return Err(DataError::SourceUnavailable("TickFlow API Key 未配置".to_string()));
        }

        let indices = Self::major_indices();
        let name_map: std::collections::HashMap<&str, &str> = indices.iter().map(|(s, n)| (*s, *n)).collect();
        let symbols: Vec<&str> = indices.iter().map(|(s, _)| *s).collect();
        let key = self.api_key()?;
        let url = format!("{}/v1/quotes", TICKFLOW_BASE_URL);

        let mut all_quotes: Vec<IndexQuote> = Vec::new();

        // TickFlow GET 每次最多 5 个标的
        for batch in symbols.chunks(5) {
            let symbols_str = batch.join(",");

            let response = self.client
                .get(&url)
                .query(&[("symbols", &symbols_str)])
                .header("X-API-Key", key)
                .send()
                .await?;

            if !response.status().is_success() {
                let status = response.status();
                let text = response.text().await.unwrap_or_default();
                return Err(DataError::SourceUnavailable(format!("TickFlow: {} - {}", status, text)));
            }

            let resp: TfQuoteResponse = response.json().await?;
            for q in resp.data {
                let price = q.last_price.unwrap_or(0.0);
                let prev = q.prev_close.unwrap_or(price);
                let change = price - prev;
                let pct = if prev != 0.0 { change / prev * 100.0 } else { 0.0 };
                all_quotes.push(IndexQuote {
                    name: q.name
                        .or_else(|| name_map.get(q.symbol.as_str()).copied().map(|n| n.to_string()))
                        .unwrap_or_else(|| q.symbol.clone()),
                    symbol: q.symbol,
                    price,
                    change,
                    change_percent: pct,
                });
            }
        }

        Ok(all_quotes)
    }
}

/// 格式化大盘指数报告
pub fn format_market_review(indices: &[IndexQuote]) -> String {
    let mut msg = String::from("📊 大盘指数\n\n");

    for idx in indices {
        let emoji = if idx.change_percent >= 0.0 { "🔴" } else { "🟢" };
        msg.push_str(&format!(
            "  {} {} {:.2} {:+.2} ({:+.2}%)\n",
            emoji, idx.name, idx.price, idx.change, idx.change_percent
        ));
    }

    msg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_to_symbol() {
        let p = TickFlowProvider::new(Client::new());

        assert_eq!(p.to_symbol("600519").unwrap(), "600519.SH");
        assert_eq!(p.to_symbol("000001").unwrap(), "000001.SZ");
        assert_eq!(p.to_symbol("SH600519").unwrap(), "600519.SH");
        assert_eq!(p.to_symbol("SZ000001").unwrap(), "000001.SZ");
        assert_eq!(p.to_symbol("hk00700").unwrap(), "00700.HK");
    }

    #[test]
    fn test_to_symbol_us_rejected() {
        let p = TickFlowProvider::new(Client::new());
        assert!(p.to_symbol("AAPL").is_err());
    }

    #[test]
    fn test_format_market_review() {
        let indices = vec![
            IndexQuote { symbol: "000001.SH".into(), name: "上证指数".into(), price: 3300.0, change: 25.0, change_percent: 0.76 },
        ];
        let result = format_market_review(&indices);
        assert!(result.contains("上证指数"));
        assert!(result.contains("3300.00"));
    }
}

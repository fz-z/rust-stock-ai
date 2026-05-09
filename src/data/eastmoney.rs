//! 东方财富数据源
//!
//! 对接东方财富免费公开 HTTP API，无需认证，优先用于 A 股行情和K线数据。

use crate::data::{DataError, DataProvider, KLine, Market, Quote, StockInfo};
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

/// 行情 API
const QUOTE_URL: &str = "https://push2.eastmoney.com/api/qt/stock/get";
/// K 线 API
const KLINE_URL: &str = "https://push2his.eastmoney.com/api/qt/stock/kline/get";

/// 按市场排序的查询字段
const QUOTE_FIELDS: &str =
    "f43,f44,f45,f46,f47,f48,f50,f51,f52,f57,f58,f60,f116,f117,f162,f167,f168,f169,f170,f171";

#[derive(Clone)]
pub struct EastMoneyProvider {
    client: Client,
}

impl EastMoneyProvider {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    /// 将股票代码转换为东财 secid 格式
    /// - A 股上海: 1.600519
    /// - A 股深圳: 0.000001
    /// - 港股: 116.00700
    fn to_secid(&self, code: &str) -> Result<String, DataError> {
        let code = code.to_uppercase();

        // 已经是完整格式
        if code.contains('.') {
            // 如果已经是 SH/SZ 前缀，转换一下
            let (market, symbol) = code.split_once('.').unwrap_or(("", &code));
            return match market {
                "SH" => Ok(format!("1.{}", symbol)),
                "SZ" => Ok(format!("0.{}", symbol)),
                _ => Ok(code),
            };
        }

        let market = Market::from_code(&code).ok_or_else(|| {
            DataError::UnsupportedMarket(format!("无法识别市场: {}", code))
        })?;

        match market {
            Market::A => {
                if let Some(stripped) = code.strip_prefix("SH") {
                    Ok(format!("1.{}", stripped))
                } else if let Some(stripped) = code.strip_prefix("SZ") {
                    Ok(format!("0.{}", stripped))
                } else if code.starts_with('6') {
                    Ok(format!("1.{}", code))
                } else {
                    Ok(format!("0.{}", code))
                }
            }
            Market::HK => {
                let symbol = code.strip_prefix("HK").unwrap_or(&code);
                Ok(format!("116.{}", symbol))
            }
            Market::US => Err(DataError::UnsupportedMarket(
                "东方财富美股行情接口不同，请使用 YFinance".to_string(),
            )),
        }
    }
}

// ─── 行情 API 响应类型 ───

#[derive(Deserialize)]
struct QuoteResponse {
    data: Option<QuoteData>,
}

#[derive(Deserialize)]
struct QuoteData {
    #[serde(rename = "f43")]
    price: Option<f64>,
    #[serde(rename = "f44")]
    high: Option<f64>,
    #[serde(rename = "f45")]
    low: Option<f64>,
    #[serde(rename = "f46")]
    open: Option<f64>,
    #[serde(rename = "f47")]
    volume: Option<f64>,
    #[serde(rename = "f48")]
    amount: Option<f64>,
    #[serde(rename = "f51")]
    change_percent: Option<f64>,
    #[serde(rename = "f52")]
    change: Option<f64>,
    #[serde(rename = "f58")]
    name: Option<String>,
    #[serde(rename = "f60")]
    prev_close: Option<f64>,
}

// ─── K 线 API 响应类型 ───

#[derive(Deserialize)]
struct KlineResponse {
    data: Option<KlineData>,
}

#[derive(Deserialize)]
struct KlineData {
    klines: Option<Vec<String>>,
}

impl EastMoneyProvider {
    /// 解析 K 线字符串: "日期,开盘,收盘,最高,最低,成交量,成交额"
    fn parse_kline_line(code: &str, line: &str) -> Option<KLine> {
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() < 7 {
            return None;
        }

        Some(KLine {
            code: code.to_string(),
            date: parts[0].to_string(),
            open: parts[1].parse().unwrap_or(0.0),
            close: parts[2].parse().unwrap_or(0.0),
            high: parts[3].parse().unwrap_or(0.0),
            low: parts[4].parse().unwrap_or(0.0),
            volume: parts[5].parse().unwrap_or(0.0),
            amount: parts[6].parse().ok(),
        })
    }
}

#[async_trait]
impl DataProvider for EastMoneyProvider {
    async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>, DataError> {
        if let Some(Market::US) = Market::from_code(code) {
            return Err(DataError::UnsupportedMarket(
                "东方财富不支持美股K线".to_string(),
            ));
        }

        let secid = self.to_secid(code)?;

        let response = self
            .client
            .get(KLINE_URL)
            .query(&[
                ("secid", secid.as_str()),
                ("klt", "101"), // 日线
                ("fqt", "1"),   // 前复权
                ("lmt", &days.to_string()),
                ("fields", "f51,f52,f53,f54,f55,f56,f57"),
            ])
            .header("Referer", "https://quote.eastmoney.com/")
            .header("User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36")
            .send()
            .await?;

        let resp: KlineResponse = response.json().await?;

        let data = resp.data.ok_or_else(|| {
            DataError::ParseError("K线数据为空".to_string())
        })?;

        let klines: Vec<KLine> = data
            .klines
            .unwrap_or_default()
            .iter()
            .filter_map(|line| Self::parse_kline_line(code, line))
            .collect();

        Ok(klines)
    }

    async fn get_quote(&self, code: &str) -> Result<Quote, DataError> {
        let market = Market::from_code(code);
        match market {
            Some(Market::US) => {
                return Err(DataError::UnsupportedMarket(
                    "东方财富不支持美股行情".to_string(),
                ));
            }
            None => {
                return Err(DataError::UnsupportedMarket(format!(
                    "无法识别市场: {}",
                    code
                )));
            }
            _ => {}
        }

        let secid = self.to_secid(code)?;

        let response = self
            .client
            .get(QUOTE_URL)
            .query(&[
                ("secid", secid.as_str()),
                ("fields", QUOTE_FIELDS),
            ])
            .header("Referer", "https://quote.eastmoney.com/")
            .header("User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36")
            .send()
            .await?;

        let resp: QuoteResponse = response.json().await?;

        let data = resp.data.ok_or_else(|| {
            DataError::ParseError("行情数据为空".to_string())
        })?;

        let price = data.price.unwrap_or(0.0);
        let change = data.change.unwrap_or(0.0);
        let change_percent = data.change_percent.unwrap_or(0.0);
        let volume = data.volume.unwrap_or(0.0);
        let amount = data.amount.unwrap_or(0.0);
        let high = data.high.unwrap_or(0.0);
        let low = data.low.unwrap_or(0.0);
        let open = data.open.unwrap_or(0.0);
        let prev_close = data.prev_close.unwrap_or(0.0);
        let name = data.name.unwrap_or_else(|| code.to_string());

        // 部分字段需要除以 100 或 1000
        // 价格类字段 (f43, f44, f45, f46, f60) 通常直接是元
        // 涨跌幅 (f51) 是百分比，涨跌额 (f52) 是元
        // 成交量 (f47) 是股，成交额 (f48) 是元

        Ok(Quote {
            code: code.to_string(),
            name,
            price,
            change,
            change_percent,
            volume,
            amount,
            high,
            low,
            open,
            prev_close,
        })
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
        "EastMoney"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_to_secid() {
        let provider = EastMoneyProvider::new(Client::new());

        assert_eq!(provider.to_secid("600519").unwrap(), "1.600519");
        assert_eq!(provider.to_secid("000001").unwrap(), "0.000001");
        assert_eq!(provider.to_secid("SH600519").unwrap(), "1.600519");
        assert_eq!(provider.to_secid("SZ000001").unwrap(), "0.000001");
        assert_eq!(provider.to_secid("hk00700").unwrap(), "116.00700");
        assert_eq!(provider.to_secid("00700").unwrap(), "116.00700");
    }

    #[test]
    fn test_to_secid_us_rejected() {
        let provider = EastMoneyProvider::new(Client::new());
        assert!(provider.to_secid("AAPL").is_err());
    }

    #[test]
    fn test_parse_kline_line() {
        let line = "2026-04-25,1600.00,1610.00,1590.00,1595.00,123456,1234567890.00";
        let kline = EastMoneyProvider::parse_kline_line("600519", line).unwrap();

        assert_eq!(kline.date, "2026-04-25");
        assert_eq!(kline.open, 1600.00);
        assert_eq!(kline.close, 1610.00);
        assert_eq!(kline.high, 1590.00);
        assert_eq!(kline.low, 1595.00);
        assert_eq!(kline.volume, 123456.0);
        assert_eq!(kline.amount, Some(1234567890.00));
    }
}

//! 股票数据获取模块
//!
//! 支持多数据源 fallback: TickFlow -> EastMoney -> Tushare -> AkShare -> YFinance

use reqwest::Client;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

pub mod akshare;
pub mod eastmoney;
pub mod sector;
pub mod tickflow;
pub mod tushare;
pub mod yfinance;

#[derive(Error, Debug)]
pub enum DataError {
    #[error("HTTP 请求失败: {0}")]
    RequestError(#[from] reqwest::Error),
    #[error("解析数据失败: {0}")]
    ParseError(String),
    #[error("数据源不可用: {0}")]
    SourceUnavailable(String),
    #[error("不支持的市场: {0}")]
    UnsupportedMarket(String),
}

/// K线数据
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KLine {
    pub code: String,
    pub date: String,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
    pub amount: Option<f64>,
}

/// 实时行情
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Quote {
    pub code: String,
    pub name: String,
    pub price: f64,
    pub change: f64,
    pub change_percent: f64,
    pub volume: f64,
    pub amount: f64,
    pub high: f64,
    pub low: f64,
    pub open: f64,
    pub prev_close: f64,
}

/// 股票基本信息
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockInfo {
    pub code: String,
    pub name: String,
    pub market: Market,
    pub list_date: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Market {
    A,      // A股
    HK,     // 港股
    US,     // 美股
}

impl Serialize for Market {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let s = match self {
            Market::A => "A",
            Market::HK => "HK",
            Market::US => "US",
        };
        serializer.serialize_str(s)
    }
}

impl<'de> Deserialize<'de> for Market {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        match s.as_str() {
            "A" => Ok(Market::A),
            "HK" => Ok(Market::HK),
            "US" => Ok(Market::US),
            _ => Err(serde::de::Error::custom(format!("Unknown market: {}", s))),
        }
    }
}

impl Market {
    /// 从股票代码推断市场
    pub fn from_code(code: &str) -> Option<Self> {
        let code = code.to_uppercase();

        // A股: 6位数字，或 sh/sz 前缀
        if code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()) {
            return Some(Market::A);
        }
        if code.starts_with("SH") || code.starts_with("SZ") {
            return Some(Market::A);
        }

        // 港股: hk 前缀，或 5 位数字（如 00700 腾讯）
        if code.starts_with("HK") {
            return Some(Market::HK);
        }
        if code.len() == 5 && code.chars().all(|c| c.is_ascii_digit()) {
            return Some(Market::HK);
        }

        // 美股: 纯字母（通常1-5个字母）
        if !code.is_empty() && code.len() <= 5 && code.chars().all(|c| c.is_ascii_alphabetic()) {
            return Some(Market::US);
        }

        None
    }
}

/// 股票数据提供者 trait
#[async_trait::async_trait]
pub trait DataProvider: Send + Sync {
    /// 获取K线数据
    async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>, DataError>;

    /// 获取实时行情
    async fn get_quote(&self, code: &str) -> Result<Quote, DataError>;

    /// 获取股票基本信息
    async fn get_stock_info(&self, code: &str) -> Result<StockInfo, DataError>;

    /// 提供者名称
    fn name(&self) -> &str;
}

/// 多数据源 provider（AkShare → YFinance fallback）
pub struct MultiProvider {
    providers: Vec<Box<dyn DataProvider>>,
}

impl MultiProvider {
    pub fn new() -> Self {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .expect("Failed to create HTTP client");

        let providers: Vec<Box<dyn DataProvider>> = vec![
            Box::new(tickflow::TickFlowProvider::new(client.clone())),
            Box::new(eastmoney::EastMoneyProvider::new(client.clone())),
            Box::new(tushare::TushareProvider::new(client.clone())),
            Box::new(akshare::AkShareProvider::new(client.clone())),
            Box::new(yfinance::YFinanceProvider::new(client.clone())),
        ];

        Self { providers }
    }

    /// 获取K线数据，尝试多个数据源
    pub async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>, DataError> {
        for provider in &self.providers {
            match provider.get_klines(code, days).await {
                Ok(data) => {
                    tracing::info!("[{}] 获取K线成功: {}", provider.name(), code);
                    return Ok(data);
                }
                Err(e) => {
                    tracing::warn!("[{}] 获取K线失败: {} - {}", provider.name(), code, e);
                }
            }
        }

        Err(DataError::SourceUnavailable(format!("所有数据源都不可用: {}", code)))
    }

    /// 获取实时行情
    pub async fn get_quote(&self, code: &str) -> Result<Quote, DataError> {
        for provider in &self.providers {
            match provider.get_quote(code).await {
                Ok(data) => {
                    tracing::info!("[{}] 获取行情成功: {}", provider.name(), code);
                    return Ok(data);
                }
                Err(e) => {
                    tracing::warn!("[{}] 获取行情失败: {} - {}", provider.name(), code, e);
                }
            }
        }

        Err(DataError::SourceUnavailable(format!("所有数据源都不可用: {}", code)))
    }
}

impl Default for MultiProvider {
    fn default() -> Self {
        Self::new()
    }
}
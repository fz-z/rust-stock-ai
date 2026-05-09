# F1 行情数据获取 实现计划

> **Goal:** 多源股票行情获取层，A/港/美三市场，链式 fallback。

**Architecture:** `DataProvider` trait 统一接口，5 个数据源独立文件实现。`MultiProvider` 持有 `Vec<Box<dyn DataProvider>>`，按序尝试。

---

## Task 1: Cargo init + 核心依赖

- [ ] **Step 1: 初始化项目**

```bash
cargo init stock-ai --name stock-ai
cd stock-ai
```

- [ ] **Step 2: 添加依赖**

```bash
cargo add tokio --features full
cargo add reqwest --features json
cargo add serde --features derive
cargo add serde_json
cargo add thiserror
cargo add async-trait
cargo add tracing
cargo add tracing-subscriber --features env-filter
cargo add chrono --features serde
```

- [ ] **Step 3: 创建 lib.rs**

```rust
pub mod data;
```

- [ ] **Step 4: 编译验证**

```bash
cargo check
```

Expected: `Finished` 无错误。

- [ ] **Step 5: 创建空数据源文件**

```bash
mkdir -p src/data
touch src/data/mod.rs src/data/tickflow.rs src/data/eastmoney.rs src/data/tushare.rs src/data/akshare.rs src/data/yfinance.rs
```

- [ ] **Step 6: Commit**

```bash
git add -A && git commit -m "chore: init project with core dependencies"
```

---

## Task 2: 数据类型定义

**Files:** `src/data/mod.rs`

- [ ] **Step 1: 写入 data/mod.rs（数据类型 + Market）**

```rust
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockInfo {
    pub code: String,
    pub name: String,
    pub market: Market,
    pub list_date: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Market { A, HK, US }

impl Serialize for Market {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where S: Serializer {
        serializer.serialize_str(match self { Market::A => "A", Market::HK => "HK", Market::US => "US" })
    }
}

impl<'de> Deserialize<'de> for Market {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where D: Deserializer<'de> {
        let s = String::deserialize(deserializer)?;
        match s.as_str() { "A" => Ok(Market::A), "HK" => Ok(Market::HK), "US" => Ok(Market::US), _ => Err(serde::de::Error::custom("Unknown")) }
    }
}

impl Market {
    pub fn from_code(code: &str) -> Option<Self> {
        let code = code.to_uppercase();
        if code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()) || code.starts_with("SH") || code.starts_with("SZ") { return Some(Market::A); }
        if code.starts_with("HK") || (code.len() == 5 && code.chars().all(|c| c.is_ascii_digit())) { return Some(Market::HK); }
        if !code.is_empty() && code.len() <= 5 && code.chars().all(|c| c.is_ascii_alphabetic()) { return Some(Market::US); }
        None
    }
}
```

- [ ] **Step 2: 更新 lib.rs，改为 `pub mod data;` 指向 mod.rs**

```rust
pub mod data;
```

- [ ] **Step 3: 编译 + 测试**

在 `mod.rs` 底部添加：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_market_a() { assert_eq!(Market::from_code("600519"), Some(Market::A)); }
    #[test]
    fn test_market_hk() { assert_eq!(Market::from_code("00700"), Some(Market::HK)); }
    #[test]
    fn test_market_us() { assert_eq!(Market::from_code("AAPL"), Some(Market::US)); }
    #[test]
    fn test_market_none() { assert_eq!(Market::from_code("abcdefg"), None); }
}
```

```bash
cargo test
```

Expected: 4 tests PASS.

- [ ] **Step 4: Commit**

```bash
git add -A && git commit -m "feat: add Market enum and core data types"
```

---

## Task 3: DataProvider trait + MultiProvider

**Files:** `src/data/mod.rs`（追加）

- [ ] **Step 1: 在 mod.rs Market impl 后追加**

```rust
#[async_trait::async_trait]
pub trait DataProvider: Send + Sync {
    async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>, DataError>;
    async fn get_quote(&self, code: &str) -> Result<Quote, DataError>;
    async fn get_stock_info(&self, code: &str) -> Result<StockInfo, DataError>;
    fn name(&self) -> &str;
}

pub struct MultiProvider {
    providers: Vec<Box<dyn DataProvider>>,
}

impl MultiProvider {
    pub fn new(providers: Vec<Box<dyn DataProvider>>) -> Self { Self { providers } }

    pub async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>, DataError> {
        for p in &self.providers {
            match p.get_klines(code, days).await {
                Ok(d) => { tracing::info!("[{}] K线成功: {}", p.name(), code); return Ok(d); }
                Err(e) => tracing::warn!("[{}] K线失败: {} - {}", p.name(), code, e),
            }
        }
        Err(DataError::SourceUnavailable(format!("所有数据源不可用: {}", code)))
    }

    pub async fn get_quote(&self, code: &str) -> Result<Quote, DataError> {
        for p in &self.providers {
            match p.get_quote(code).await {
                Ok(d) => { tracing::info!("[{}] 行情成功: {}", p.name(), code); return Ok(d); }
                Err(e) => tracing::warn!("[{}] 行情失败: {} - {}", p.name(), code, e),
            }
        }
        Err(DataError::SourceUnavailable(format!("所有数据源不可用: {}", code)))
    }
}

impl Default for MultiProvider {
    fn default() -> Self { Self::new() }
}
```

- [ ] **Step 2: 编译验证**

```bash
cargo check
```

- [ ] **Step 3: Commit**

```bash
git add -A && git commit -m "feat: add DataProvider trait and MultiProvider fallback"
```

---

## Task 4: TickFlow 数据源

**File:** `src/data/tickflow.rs`

- [ ] **Step 1: 实现完整 TickFlowProvider**

```rust
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use crate::data::{DataError, DataProvider, KLine, Market, Quote, StockInfo};

const BASE_URL: &str = "https://api.tickflow.org";

pub struct TickFlowProvider { client: Client, api_key: Option<String> }

impl TickFlowProvider {
    pub fn new(client: Client) -> Self {
        let api_key = std::env::var("TICKFLOW_API_KEY").ok();
        if api_key.is_some() { tracing::info!("TickFlow: API Key 已配置"); }
        Self { client, api_key }
    }
    fn has_key(&self) -> bool { self.api_key.is_some() }
    fn api_key(&self) -> Result<&str, DataError> {
        self.api_key.as_deref().ok_or(DataError::SourceUnavailable("未配置 TICKFLOW_API_KEY".into()))
    }
    pub fn major_indices() -> Vec<(&'static str, &'static str)> {
        vec![("000001.SH","上证指数"),("399001.SZ","深证成指"),("399006.SZ","创业板指"),("000688.SH","科创50"),("000016.SH","上证50"),("000300.SH","沪深300"),("399905.SZ","中证500")]
    }
    fn to_symbol(&self, code: &str) -> Result<String, DataError> {
        let c = code.to_uppercase();
        if c.contains('.') { return Ok(c); }
        if let Some(s) = c.strip_prefix("SH") { return Ok(format!("{}.SH", s)); }
        if let Some(s) = c.strip_prefix("SZ") { return Ok(format!("{}.SZ", s)); }
        if let Some(s) = c.strip_prefix("HK") { return Ok(format!("{}.HK", s)); }
        match Market::from_code(&c).ok_or(DataError::UnsupportedMarket("".into()))? {
            Market::A if c.starts_with('6') => Ok(format!("{}.SH", c)),
            Market::A => Ok(format!("{}.SZ", c)),
            Market::HK => Ok(format!("{}.HK", c)),
            Market::US => Err(DataError::UnsupportedMarket("TickFlow 不支持美股".into())),
        }
    }
}

#[derive(Deserialize)] struct TfQuoteResponse { data: Vec<TfQuote> }
#[derive(Deserialize)] struct TfQuote { symbol: String, name: Option<String>, last_price: Option<f64>, prev_close: Option<f64>, open: Option<f64>, high: Option<f64>, low: Option<f64>, volume: Option<f64>, amount: Option<f64> }

#[derive(Deserialize)] struct TfKlineResponse { data: Option<TfKlineData> }
#[derive(Deserialize)] struct TfKlineData { timestamp: Option<Vec<i64>>, open: Option<Vec<f64>>, high: Option<Vec<f64>>, low: Option<Vec<f64>>, close: Option<Vec<f64>>, volume: Option<Vec<f64>>, amount: Option<Vec<f64>> }

#[async_trait]
impl DataProvider for TickFlowProvider {
    fn name(&self) -> &str { "TickFlow" }

    async fn get_quote(&self, code: &str) -> Result<Quote, DataError> {
        if !self.has_key() { return Err(DataError::SourceUnavailable("TickFlow API Key 未配置".into())); }
        let sym = self.to_symbol(code).map_err(|_| DataError::UnsupportedMarket(format!("不支持: {}", code)))?;
        let key = self.api_key()?;
        let resp: TfQuoteResponse = self.client.get(format!("{}/v1/quotes", BASE_URL))
            .query(&[("symbols", &sym)]).header("X-API-Key", key).send().await?.json().await?;
        let q = resp.data.into_iter().next().ok_or(DataError::ParseError("无行情数据".into()))?;
        let price = q.last_price.unwrap_or(0.0);
        let prev_close = q.prev_close.unwrap_or(price);
        let change = price - prev_close;
        Ok(Quote { code: code.into(), name: q.name.unwrap_or_else(|| code.into()), price, change,
            change_percent: if prev_close != 0.0 { change / prev_close * 100.0 } else { 0.0 },
            volume: q.volume.unwrap_or(0.0), amount: q.amount.unwrap_or(0.0),
            high: q.high.unwrap_or(0.0), low: q.low.unwrap_or(0.0), open: q.open.unwrap_or(0.0), prev_close })
    }

    async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>, DataError> {
        if !self.has_key() { return Err(DataError::SourceUnavailable("TickFlow API Key 未配置".into())); }
        let sym = self.to_symbol(code).map_err(|_| DataError::UnsupportedMarket(format!("不支持: {}", code)))?;
        let key = self.api_key()?;
        let resp: TfKlineResponse = self.client.get(format!("{}/v1/klines", BASE_URL))
            .query(&[("symbol", &sym), ("period", "1d"), ("count", &days.to_string()), ("adjust", "forward")])
            .header("X-API-Key", key).send().await?.json().await?;
        let data = resp.data.unwrap_or(TfKlineData { timestamp: None, open: None, high: None, low: None, close: None, volume: None, amount: None });
        let ts = data.timestamp.unwrap_or_default();
        let os = data.open.unwrap_or_default(); let hs = data.high.unwrap_or_default(); let ls = data.low.unwrap_or_default();
        let cs = data.close.unwrap_or_default(); let vols = data.volume.unwrap_or_default(); let amts = data.amount.unwrap_or_default();
        Ok(ts.iter().enumerate().map(|(i, t)| KLine {
            code: code.into(), date: chrono::DateTime::from_timestamp_millis(*t).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
            open: os.get(i).copied().unwrap_or(0.0), high: hs.get(i).copied().unwrap_or(0.0),
            low: ls.get(i).copied().unwrap_or(0.0), close: cs.get(i).copied().unwrap_or(0.0),
            volume: vols.get(i).copied().unwrap_or(0.0), amount: amts.get(i).copied(),
        }).collect())
    }

    async fn get_stock_info(&self, code: &str) -> Result<StockInfo, DataError> {
        let m = Market::from_code(code).unwrap_or(Market::A);
        Ok(StockInfo { code: code.into(), name: code.into(), market: m, list_date: None })
    }
}

/// 大盘指数行情
#[derive(Debug, Clone)]
pub struct IndexQuote { pub symbol: String, pub name: String, pub price: f64, pub change: f64, pub change_percent: f64 }

impl TickFlowProvider {
    pub async fn get_major_indices(&self) -> Result<Vec<IndexQuote>, DataError> {
        if !self.has_key() { return Err(DataError::SourceUnavailable("TickFlow API Key 未配置".into())); }
        let indices = Self::major_indices();
        let name_map: std::collections::HashMap<&str, &str> = indices.iter().map(|(s,n)| (*s, *n)).collect();
        let symbols: Vec<&str> = indices.iter().map(|(s,_)| *s).collect();
        let key = self.api_key()?;
        let mut all = Vec::new();
        for batch in symbols.chunks(5) {
            let resp: TfQuoteResponse = self.client.get(format!("{}/v1/quotes", BASE_URL))
                .query(&[("symbols", &batch.join(","))]).header("X-API-Key", key).send().await?.json().await?;
            for q in resp.data {
                let p = q.last_price.unwrap_or(0.0); let prev = q.prev_close.unwrap_or(p);
                let chg = p - prev; let pct = if prev != 0.0 { chg / prev * 100.0 } else { 0.0 };
                all.push(IndexQuote { name: q.name.or_else(|| name_map.get(q.symbol.as_str()).map(|s| s.to_string())).unwrap_or(q.symbol), symbol: q.symbol, price: p, change: chg, change_percent: pct });
            }
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn test_to_symbol() {
        let p = TickFlowProvider::new(Client::new());
        assert_eq!(p.to_symbol("600519").unwrap(), "600519.SH");
        assert_eq!(p.to_symbol("000001").unwrap(), "000001.SZ");
        assert!(p.to_symbol("AAPL").is_err());
    }
}
```

- [ ] **Step 2: 编译 + 测试**

```bash
cargo test tickflow
```

Expected: to_symbol tests PASS.

- [ ] **Step 3: Commit**

```bash
git add -A && git commit -m "feat: add TickFlow data provider with index quotes"
```

---

## Task 5: 东方财富数据源

**File:** `src/data/eastmoney.rs`

- [ ] **Step 1: 实现 EastMoneyProvider（完整 K 线解析）**

```rust
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use crate::data::{DataError, DataProvider, KLine, Market, Quote, StockInfo};

pub struct EastMoneyProvider { client: Client }
impl EastMoneyProvider { pub fn new(client: Client) -> Self { Self { client } } }

#[derive(Deserialize)] struct EmQuoteResponse { data: Option<EmQuoteData> }
#[derive(Deserialize)] struct EmQuoteData {
    #[serde(rename="f43")] price: Option<f64>, #[serde(rename="f44")] high: Option<f64>,
    #[serde(rename="f45")] low: Option<f64>, #[serde(rename="f46")] open: Option<f64>,
    #[serde(rename="f47")] volume: Option<f64>, #[serde(rename="f48")] amount: Option<f64>,
    #[serde(rename="f51")] change_percent: Option<f64>, #[serde(rename="f52")] change: Option<f64>,
    #[serde(rename="f58")] name: Option<String>, #[serde(rename="f60")] prev_close: Option<f64>,
}
#[derive(Deserialize)] struct EmKlineResponse { data: Option<EmKlineData> }
#[derive(Deserialize)] struct EmKlineData { klines: Option<Vec<String>> }

impl EastMoneyProvider {
    fn to_secid(&self, code: &str) -> Result<String, DataError> {
        let c = code.to_uppercase();
        if c.contains('.') { let (m, s) = c.split_once('.').unwrap_or(("",&c)); return match m { "SH" => Ok(format!("1.{}", s)), "SZ" => Ok(format!("0.{}", s)), _ => Ok(c) }; }
        match Market::from_code(&c).ok_or(DataError::UnsupportedMarket("".into()))? {
            Market::A => if c.starts_with('6') { Ok(format!("1.{}", c)) } else { Ok(format!("0.{}", c)) },
            Market::HK => { let s = c.strip_prefix("HK").unwrap_or(&c); Ok(format!("116.{}", s)) }
            Market::US => Err(DataError::UnsupportedMarket("东方财富不支持美股".into())),
        }
    }
    fn parse_kline(code: &str, line: &str) -> Option<KLine> {
        let p: Vec<&str> = line.split(',').collect();
        if p.len() < 7 { return None; }
        Some(KLine { code: code.into(), date: p[0].into(), open: p[1].parse().unwrap_or(0.0),
            high: p[3].parse().unwrap_or(0.0), low: p[4].parse().unwrap_or(0.0),
            close: p[2].parse().unwrap_or(0.0), volume: p[5].parse().unwrap_or(0.0), amount: p[6].parse().ok() })
    }
}

#[async_trait]
impl DataProvider for EastMoneyProvider {
    fn name(&self) -> &str { "EastMoney" }
    async fn get_quote(&self, code: &str) -> Result<Quote, DataError> {
        if matches!(Market::from_code(code), Some(Market::US)) { return Err(DataError::UnsupportedMarket("东方财富不支持美股".into())); }
        let secid = self.to_secid(code)?;
        let resp: EmQuoteResponse = self.client.get("https://push2.eastmoney.com/api/qt/stock/get")
            .query(&[("secid", &secid), ("fields", "f43,f44,f45,f46,f47,f48,f50,f51,f52,f57,f58,f60")])
            .header("Referer", "https://quote.eastmoney.com/").send().await?.json().await?;
        let d = resp.data.ok_or(DataError::ParseError("行情数据为空".into()))?;
        Ok(Quote { code: code.into(), name: d.name.unwrap_or_else(|| code.into()), price: d.price.unwrap_or(0.0),
            change: d.change.unwrap_or(0.0), change_percent: d.change_percent.unwrap_or(0.0),
            volume: d.volume.unwrap_or(0.0), amount: d.amount.unwrap_or(0.0),
            high: d.high.unwrap_or(0.0), low: d.low.unwrap_or(0.0), open: d.open.unwrap_or(0.0),
            prev_close: d.prev_close.unwrap_or(0.0) })
    }
    async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>, DataError> {
        if matches!(Market::from_code(code), Some(Market::US)) { return Err(DataError::UnsupportedMarket("东方财富不支持美股K线".into())); }
        let secid = self.to_secid(code)?;
        let resp: EmKlineResponse = self.client.get("https://push2his.eastmoney.com/api/qt/stock/kline/get")
            .query(&[("secid", &secid), ("klt", "101"), ("fqt", "1"), ("lmt", &days.to_string()), ("fields", "f51,f52,f53,f54,f55,f56,f57")])
            .header("Referer", "https://quote.eastmoney.com/").send().await?.json().await?;
        let data = resp.data.ok_or(DataError::ParseError("K线数据为空".into()))?;
        Ok(data.klines.unwrap_or_default().iter().filter_map(|l| Self::parse_kline(code, l)).collect())
    }
    async fn get_stock_info(&self, code: &str) -> Result<StockInfo, DataError> {
        let m = Market::from_code(code).ok_or(DataError::UnsupportedMarket("".into()))?;
        Ok(StockInfo { code: code.into(), name: code.into(), market: m, list_date: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn test_to_secid() {
        let p = EastMoneyProvider::new(Client::new());
        assert_eq!(p.to_secid("600519").unwrap(), "1.600519");
        assert_eq!(p.to_secid("000001").unwrap(), "0.000001");
    }
    #[test] fn test_parse_kline() {
        let k = EastMoneyProvider::parse_kline("600519", "2026-04-25,1600.00,1610.00,1590.00,1595.00,123456,1234567890.00").unwrap();
        assert_eq!(k.date, "2026-04-25"); assert_eq!(k.close, 1610.00);
    }
}
```

- [ ] **Step 2: 编译 + 测试**

```bash
cargo test eastmoney
```

- [ ] **Step 3: Commit**

```bash
git add -A && git commit -m "feat: add EastMoney data provider"
```

---

## Task 6: Tushare 数据源

**File:** `src/data/tushare.rs`

完整代码见源文件 `src/data/tushare.rs`（约 290 行），要点：
- `TushareRequest`/`TushareResponse` 通用请求模型
- `call_api()` 封装 token 校验 + HTTP POST + 错误码检测
- `get_klines()` 调用 `daily` API，`get_quote()` 取最近 1 日 K 线当行情
- `get_stock_info()` 调用 `stock_basic` API 查名称和上市日期
- `to_ts_code()` 代码转 `600519.SH` 格式
- 单元测试：`to_ts_code` 各种格式

- [ ] **Step 1: 写入完整 tushare.rs**

```bash
# 此文件较长（约 290 行），完整代码已有。执行:
cargo check
cargo test tushare
```

Expected: 编译通过，to_ts_code 测试 PASS。

- [ ] **Step 2: Commit**

```bash
git add -A && git commit -m "feat: add Tushare data provider"
```

---

## Task 7: AkShare + YFinance 数据源

**Files:** `src/data/akshare.rs`, `src/data/yfinance.rs`

AkShare 通过雪球 API 获取 A 股行情（约 165 行）。YFinance 通过 Yahoo Finance API 获取港/美股行情和 K 线（约 330 行，含复杂的 timestamp + indicators 列式解析）。

- [ ] **Step 1: 写入两个文件**

完整代码见现有源文件。

```bash
cargo check
cargo test akshare yfinance
```

- [ ] **Step 2: Commit**

```bash
git add -A && git commit -m "feat: add AkShare and YFinance data providers"
```

---

## Task 8: MultiProvider 工厂 + lib.rs 导出

- [ ] **Step 1: 在 mod.rs 添加完整工厂方法**

```rust
impl MultiProvider {
    pub fn with_default_chain() -> Self {
        use reqwest::Client;
        let client = Client::builder().timeout(std::time::Duration::from_secs(30)).build().expect("client");
        Self { providers: vec![
            Box::new(tickflow::TickFlowProvider::new(client.clone())),
            Box::new(eastmoney::EastMoneyProvider::new(client.clone())),
            Box::new(tushare::TushareProvider::new(client.clone())),
            Box::new(akshare::AkShareProvider::new(client.clone())),
            Box::new(yfinance::YFinanceProvider::new(client.clone())),
        ]}
    }
}
```

- [ ] **Step 2: 更新 lib.rs**

```rust
pub mod data;
pub use data::{KLine, MultiProvider, Quote, StockInfo};
```

- [ ] **Step 3: 验证全链路**

```bash
cargo build --release
cargo test
```

Expected: 全部编译通过，所有单元测试 PASS。

- [ ] **Step 4: Commit**

```bash
git add -A && git commit -m "feat: add MultiProvider default factory and complete data layer"
```

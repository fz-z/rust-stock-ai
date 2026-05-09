# Stock Recommendation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a `stock recommend --sector <name>` command that selects 2-3 top stocks from an industry sector using technical scoring + LLM comparison.

**Architecture:** New `data/sector.rs` provides sector→stock-list resolution (EastMoney free API primary, Tushare fallback). New `recommend.rs` handles the pipeline: resolve sector, batch-fetch quotes+klines, score all stocks technically, feed top 5 to LLM for pairwise comparison, return ranked recommendations. CLI and API entries share the same pipeline function.

**Tech Stack:** Rust, reqwest (HTTP), serde (JSON), tokio (async/semaphore), existing MultiProvider/LLM/News infrastructure.

---

### Task 1: Create `data/sector.rs` — types, trait, and EastMoney provider

**Files:**
- Create: `src/data/sector.rs`
- Modify: `src/lib.rs:9` (add `pub mod sector;` inside data module — actually `data.rs` uses `pub mod` declarations)

**Background:** EastMoney has a free, no-auth API for sector search and constituent stock listing. The search API resolves a Chinese name like "白酒" to a BK code like "BK0477". The list API returns all stock codes in that sector.

- [ ] **Step 1: Read `src/data.rs` to see how modules are declared**

```bash
head -12 src/data.rs
```

- [ ] **Step 2: Read `src/lib.rs` to see the re-exports**

```bash
cat src/lib.rs
```

- [ ] **Step 3: Create `src/data/sector.rs` with SectorInfo, SectorProvider trait, and EastMoneySectorProvider**

```rust
//! 板块数据模块
//!
//! 对接东方财富免费板块 API（优先）和 Tushare 行业分类（fallback）。

use crate::data::DataError;
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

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

    /// 如果输入已经是 BK 代码，直接返回；否则搜索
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
```

Note: The file needs `use async_trait::async_trait;` which is already a project dependency.

- [ ] **Step 4: Verify it compiles**

```bash
cargo check 2>&1
```

Expected: compiles with warnings at most.

---

### Task 2: Add Tushare sector fallback + MultiSectorProvider

**Files:**
- Modify: `src/data/sector.rs` (append)

- [ ] **Step 1: Add TushareSectorProvider to `src/data/sector.rs`**

Append after the EastMoney code:

```rust
// ─── Tushare 实现 ───

use serde::Serialize;

const TUSHARE_URL: &str = "http://api.tushare.pro";

#[derive(Clone)]
pub struct TushareSectorProvider {
    client: Client,
    token: Option<String>,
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

        // ts_code 格式 "600519.SH" → 提取代码部分
        let ts_col = data.fields.iter().position(|f| f == "ts_code");
        let stocks: Vec<String> = data.items.iter().filter_map(|item| {
            ts_col.and_then(|col| item.get(col)).and_then(|v| v.as_ref()).map(|v| {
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
```

- [ ] **Step 2: Add MultiSectorProvider to `src/data/sector.rs`**

```rust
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
```

- [ ] **Step 3: Verify compiles**

```bash
cargo check 2>&1
```

Expected: compiles.

---

### Task 3: Create `recommend.rs` — types, scoring, and pipeline

**Files:**
- Create: `src/recommend.rs`

- [ ] **Step 1: Read the existing pipeline for reference**

```bash
head -30 src/pipeline.rs
```

- [ ] **Step 2: Create `src/recommend.rs` with types and scoring function**

```rust
//! 股票推荐模块
//!
//! 技术面打分初筛 → LLM 横向对比精选。

use std::sync::Arc;
use tokio::sync::Semaphore;

use crate::data::{MultiProvider, Quote};
use crate::data::sector::MultiSectorProvider;
use crate::indicator::TechnicalIndicators;
use crate::llm::LlmClient;
use crate::news::NewsClient;
use crate::data::DataError;

/// 推荐股票
#[derive(Debug, Clone, serde::Serialize)]
pub struct RecommendedStock {
    pub code: String,
    pub name: String,
    pub score: u32,
    pub price: f64,
    pub change_pct: f64,
    pub reason: String,
    pub action: String,
    pub risk_level: String,
    pub buy_price: Option<f64>,
    pub stop_loss: Option<f64>,
    pub target_price: Option<f64>,
}

/// 推荐结果
#[derive(Debug, Clone, serde::Serialize)]
pub struct RecommendationResult {
    pub sector: String,
    pub total: usize,
    pub recommendations: Vec<RecommendedStock>,
}

/// 带评分的候选股（内部使用）
struct ScoredStock {
    code: String,
    name: String,
    score: u32,
    quote: Quote,
    indicators: TechnicalIndicators,
}

/// 技术面打分（5 维度，满分 100）
fn score_stock(indicators: &TechnicalIndicators, quote: &Quote) -> u32 {
    let mut score = 0u32;

    // 1. 趋势 (20分) — 多头排列
    if indicators.ma.is_bullish() {
        score += 20;
    } else if indicators.ma.ma5 > indicators.ma.ma10 {
        score += 10;
    }

    // 2. 动量 (20分) — MACD
    if indicators.macd.macd > 0.0 {
        score += 20;
    } else if indicators.macd.dif > indicators.macd.dea {
        score += 10;
    }

    // 3. 超买超卖 (20分) — RSI
    let rsi = (indicators.rsi.rsi6 + indicators.rsi.rsi12) / 2.0;
    if rsi >= 30.0 && rsi <= 70.0 {
        score += 20;
    } else if (rsi >= 20.0 && rsi < 30.0) || (rsi > 70.0 && rsi <= 80.0) {
        score += 10;
    }

    // 4. 量价 (20分) — 量比
    let vr = indicators.volume.volume_ratio;
    if vr >= 0.8 && vr <= 2.0 {
        score += 20;
    } else if vr > 2.0 && vr <= 3.0 {
        score += 10;
    } else if vr >= 0.5 && vr < 0.8 {
        score += 10;
    }

    // 5. 乖离 (20分)
    let dev = indicators.ma.deviation_rate(quote.price).abs();
    if dev < 5.0 {
        score += 20;
    } else if dev < 10.0 {
        score += 10;
    }

    score
}

/// 推荐流水线
pub async fn run_recommend(
    sector: &str,
    count: usize,
    provider: &MultiProvider,
    sector_provider: &MultiSectorProvider,
    news: Option<&NewsClient>,
    llm: Option<&LlmClient>,
) -> Result<RecommendationResult, String> {
    let limit = std::cmp::max(count, 1);

    // 1. 获取板块成分股
    let stock_codes = sector_provider.get_sector_stocks(sector).await
        .map_err(|e| format!("获取板块成分股失败: {}", e))?;

    if stock_codes.is_empty() {
        return Err(format!("板块 {} 没有成分股", sector));
    }

    let total = stock_codes.len();
    tracing::info!("板块 {} 共 {} 只成分股", sector, total);

    // 2. 并发获取行情 + K 线 + 打分
    let semaphore = Arc::new(Semaphore::new(3));
    let mut candidates: Vec<ScoredStock> = Vec::new();

    let mut handles = Vec::new();
    for code in &stock_codes {
        let code = code.clone();
        let provider = provider; // &MultiProvider, Copy-like ref
        let sem = Arc::clone(&semaphore);

        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire().await;

            let quote = provider.get_quote(&code).await.ok()?;
            let klines = provider.get_klines(&code, 60).await.unwrap_or_default();
            if klines.is_empty() {
                return None;
            }

            let indicators = TechnicalIndicators::from_klines(&klines);
            let score = score_stock(&indicators, &quote);

            Some(ScoredStock {
                code,
                name: quote.name.clone(),
                score,
                quote,
                indicators,
            })
        }));
    }

    for handle in handles {
        if let Ok(Some(c)) = handle.await {
            candidates.push(c);
        }
    }

    // 3. 按得分排序，取 Top 5（或全部如果 ≤ 5）
    candidates.sort_by(|a, b| b.score.cmp(&a.score));
    let top_n = if candidates.len() <= 5 { candidates.len() } else { 5 };
    let top_candidates: Vec<ScoredStock> = candidates.into_iter().take(top_n).collect();

    // 4. LLM 精选
    let llm = match llm {
        Some(c) => c,
        None => {
            // 降级：直接返回技术面排名
            let recommendations: Vec<RecommendedStock> = top_candidates
                .into_iter()
                .take(limit)
                .map(|c| RecommendedStock {
                    code: c.code,
                    name: c.name,
                    score: c.score,
                    price: c.quote.price,
                    change_pct: c.quote.change_percent,
                    reason: format!("技术面得分 {}/100", c.score),
                    action: if c.score >= 60 { "关注".into() } else { "观望".into() },
                    risk_level: if c.score >= 70 { "低".into() } else { "中".into() },
                    buy_price: None,
                    stop_loss: None,
                    target_price: None,
                })
                .collect();

            return Ok(RecommendationResult {
                sector: sector.to_string(),
                total,
                recommendations,
            });
        }
    };

    // 为 Top 5 获取新闻
    let mut detailed_candidates = Vec::new();
    for c in top_candidates {
        let news_text = match news {
            Some(nc) => {
                match nc.search_stock_news(&c.code, &c.name, 3).await {
                    Ok(items) => crate::news::format_news_for_prompt(&items),
                    Err(_) => String::new(),
                }
            }
            None => String::new(),
        };

        detailed_candidates.push((c, news_text));
    }

    // 5. 构建 LLM 横向对比 prompt
    let prompt = build_comparison_prompt(sector, &detailed_candidates);

    let response = llm.chat_simple(&prompt).await
        .map_err(|e| format!("LLM 调用失败: {}", e))?;

    // 6. 解析结果
    let recommendations = parse_comparison_result(&response, &detailed_candidates, limit);

    Ok(RecommendationResult {
        sector: sector.to_string(),
        total,
        recommendations,
    })
}
```

- [ ] **Step 3: Verify compiles** (will fail due to missing prompt/parse functions — expected)

```bash
cargo check 2>&1 | head -20
```

---

### Task 4: Add LLM prompt template and response parser to `recommend.rs`

**Files:**
- Modify: `src/recommend.rs` (append)

- [ ] **Step 1: Read the existing prompt template to match style**

```bash
head -80 src/llm/prompt.rs
```

- [ ] **Step 2: Append prompt builder and parser to `src/recommend.rs`**

```rust
use crate::data::KLine;

/// 构建横向对比 Prompt
fn build_comparison_prompt(
    sector_name: &str,
    candidates: &[(ScoredStock, String)],
) -> String {
    let mut stocks_text = String::new();
    for (i, (c, news_text)) in candidates.iter().enumerate() {
        stocks_text.push_str(&format!(
            r#"### {}. {} ({})
现价: {:.2}  涨跌: {:+.2}%  得分: {}/100
均线: MA5={:.2} MA10={:.2} MA20={:.2}（{}）
MACD: DIF={:.4} DEA={:.4} MACD柱={:.4}（{}）
KDJ: K={:.1} D={:.1} J={:.1}
RSI(6/12): {:.1}/{:.1}
量比: {:.2}
乖离率: {:.1}%
新闻: {}
"#,
            i + 1,
            c.name,
            c.code,
            c.quote.price,
            c.quote.change_percent,
            c.score,
            c.indicators.ma.ma5,
            c.indicators.ma.ma10,
            c.indicators.ma.ma20,
            if c.indicators.ma.is_bullish() { "多头" } else { "非多头" },
            c.indicators.macd.dif,
            c.indicators.macd.dea,
            c.indicators.macd.macd,
            if c.indicators.macd.macd > 0.0 { "红柱" } else { "绿柱" },
            c.indicators.kdj.k,
            c.indicators.kdj.d,
            c.indicators.kdj.j,
            c.indicators.rsi.rsi6,
            c.indicators.rsi.rsi12,
            c.indicators.volume.volume_ratio,
            c.indicators.ma.deviation_rate(c.quote.price),
            if news_text.is_empty() || news_text == "暂无相关新闻" {
                "暂无"
            } else {
                &news_text[..news_text.len().min(200)]
            },
        ));
    }

    format!(
        r#"你是一位专业股票分析师。从以下 {} 只候选股中选出最值得投资的 2-3 只股票。

## 板块: {}

{}

## 要求

请严格按照以下 JSON 格式输出（不要输出其他内容）：

```json
[{{
  "code": "股票代码",
  "reason": "推荐理由（50字以内）",
  "action": "买入/观望",
  "risk_level": "低/中/高",
  "buy_price": 买入价或null,
  "stop_loss": 止损价或null,
  "target_price": 目标价或null
}}]
```

选股原则：
1. 优先多头排列、MACD 红柱、RSI 正常的股票
2. 淘汰乖离率过高（>10%）的股票
3. 结合新闻舆情判断风险
4. 按推荐度排序，最推荐的排第一

⚠️ 以上分析仅供参考，不构成投资建议。"#,
        candidates.len(),
        sector_name,
        stocks_text,
    )
}

/// 解析 LLM 横向对比结果
fn parse_comparison_result(
    response: &str,
    candidates: &[(ScoredStock, String)],
    limit: usize,
) -> Vec<RecommendedStock> {
    // 尝试提取 JSON 数组
    let json_text = if let Some(start) = response.find("[{") {
        if let Some(end) = response.rfind("}]") {
            &response[start..=end + 1]
        } else {
            response
        }
    } else {
        response
    };

    #[derive(Deserialize)]
    struct LlmRecommendation {
        code: String,
        reason: Option<String>,
        action: Option<String>,
        risk_level: Option<String>,
        buy_price: Option<f64>,
        stop_loss: Option<f64>,
        target_price: Option<f64>,
    }

    if let Ok(parsed) = serde_json::from_str::<Vec<LlmRecommendation>>(json_text) {
        return parsed.into_iter().take(limit).map(|r| {
            let matched = candidates.iter().find(|(c, _)| c.code == r.code);
            let (score, price, change_pct, name) = match matched {
                Some((c, _)) => (c.score, c.quote.price, c.quote.change_percent, c.name.clone()),
                None => (0, 0.0, 0.0, r.code.clone()),
            };
            RecommendedStock {
                code: r.code.clone(),
                name,
                score,
                price,
                change_pct,
                reason: r.reason.unwrap_or_default(),
                action: r.action.unwrap_or_else(|| "观望".into()),
                risk_level: r.risk_level.unwrap_or_else(|| "中".into()),
                buy_price: r.buy_price,
                stop_loss: r.stop_loss,
                target_price: r.target_price,
            }
        }).collect();
    }

    // 降级：返回前 N 个候选
    candidates.iter().take(limit).map(|(c, _)| {
        RecommendedStock {
            code: c.code.clone(),
            name: c.name.clone(),
            score: c.score,
            price: c.quote.price,
            change_pct: c.quote.change_percent,
            reason: format!("技术面得分 {}/100", c.score),
            action: if c.score >= 60 { "关注".into() } else { "观望".into() },
            risk_level: if c.score >= 70 { "低".into() } else { "中".into() },
            buy_price: None,
            stop_loss: None,
            target_price: None,
        }
    }).collect()
}
```

- [ ] **Step 3: Add serde::Deserialize derive import if needed** — already at top of file from Task 3.

- [ ] **Step 4: Verify compiles**

```bash
cargo check 2>&1
```

Expected: compiles with warnings at most.

---

### Task 5: Register module in `lib.rs` and `data.rs`

**Files:**
- Modify: `src/data.rs` (add `pub mod sector;`)
- Modify: `src/lib.rs` (add `pub use` for new types)

- [ ] **Step 1: Add sector module to `src/data.rs`**

Add after line 9 (`pub mod tickflow;`):

```rust
pub mod sector;
```

- [ ] **Step 2: Add re-exports to `src/lib.rs`**

Add after line 19 (`pub use pipeline::...`):

```rust
pub use data::sector::{MultiSectorProvider, SectorInfo, SectorProvider};
pub use recommend::{RecommendationResult, RecommendedStock, run_recommend};
```

And add `pub mod recommend;` to the module declarations (after `pub mod notify;` on line 7):

```rust
pub mod recommend;
```

- [ ] **Step 3: Verify compiles**

```bash
cargo check 2>&1
```

Expected: compiles.

---

### Task 6: Add CLI `recommend` subcommand

**Files:**
- Modify: `src/main.rs`

- [ ] **Step 1: Read current main.rs Command enum**

```bash
grep -n "enum Command" src/main.rs
```

- [ ] **Step 2: Add Recommend variant to Command enum**

In `src/main.rs`, add after the `Market` variant (around line 62):

```rust
    /// 从指定行业板块推荐优质股
    Recommend {
        /// 板块名称或代码（如 白酒、BK0477）
        #[arg(long, short)]
        sector: String,

        /// 推荐数量，默认 3
        #[arg(long, short = 'n', default_value = "3")]
        count: usize,
    },
```

- [ ] **Step 3: Add handler in the command match block** (around line 237, after `Command::Market` handler, before closing braces of the command match):

```rust
            Command::Recommend { sector, count } => {
                let config = match Config::from_env() {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::error!("配置加载失败: {}", e);
                        process::exit(1);
                    }
                };

                let provider = MultiProvider::new();
                let http_client = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(30))
                    .build()
                    .expect("Failed to create HTTP client");
                let sector_provider = stock_ai::MultiSectorProvider::new(http_client.clone());

                let llm = LlmConfig::from_env().map(|cfg| {
                    tracing::info!("LLM: {} @ {}", cfg.model, cfg.base_url);
                    LlmClient::new(cfg)
                });

                let news = std::env::var("ANSPIRE_API_KEY").ok().map(|_| {
                    NewsClient::new(http_client)
                });

                tracing::info!("板块推荐: {} (数量: {})", sector, count);

                match stock_ai::run_recommend(
                    &sector,
                    count,
                    &provider,
                    &sector_provider,
                    news.as_ref(),
                    llm.as_ref(),
                ).await {
                    Ok(result) => {
                        println!("\n📊 板块: {}（共 {} 只成分股）\n", result.sector, result.total);
                        for (i, r) in result.recommendations.iter().enumerate() {
                            println!("{}. {} ({})  得分: {}/100  ${:.2}  {:+.2}%",
                                i + 1, r.name, r.code, r.score, r.price, r.change_pct);
                            println!("   理由: {}", r.reason);
                            println!("   操作: {}  风险: {}", r.action, r.risk_level);
                            if let Some(bp) = r.buy_price {
                                println!("   买入: {:.2}  止损: {:.2}  目标: {:.2}",
                                    bp,
                                    r.stop_loss.unwrap_or(0.0),
                                    r.target_price.unwrap_or(0.0));
                            }
                            println!();
                        }

                        // 推送通知
                        if !config.no_notify {
                            if let Some(cfg) = stock_ai::notify::NotifyConfig::from_env() {
                                let notifier = stock_ai::notify::NotifyClient::new(cfg);
                                let mut msg = format!("📊 板块推荐: {}\n\n", result.sector);
                                for (i, r) in result.recommendations.iter().enumerate() {
                                    msg.push_str(&format!(
                                        "{}. {} ({})  {}/100分  {:.2}\n理由: {}\n操作: {} 风险: {}\n\n",
                                        i + 1, r.name, r.code, r.score,
                                        r.price, r.reason, r.action, r.risk_level
                                    ));
                                }
                                if let Err(e) = notifier.send_markdown("板块推荐", &msg).await {
                                    tracing::warn!("推送失败: {}", e);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        tracing::error!("推荐失败: {}", e);
                        eprintln!("推荐失败: {}", e);
                        process::exit(1);
                    }
                }
                return;
            }
```

- [ ] **Step 4: Verify compiles**

```bash
cargo check 2>&1
```

---

### Task 7: Add API endpoint `POST /api/recommend`

**Files:**
- Modify: `src/web.rs`

- [ ] **Step 1: Read current web.rs routes and state**

```bash
grep -n "pub struct AppState" src/web.rs
grep -n "pub fn router" src/web.rs
```

- [ ] **Step 2: Add `sector` to `AppState`**

Add field to `AppState` struct (after `tickflow`):

```rust
    pub sector: Arc<MultiSectorProvider>,
```

- [ ] **Step 3: Add the import**

At the top of `web.rs`, add:

```rust
use crate::data::sector::MultiSectorProvider;
use crate::recommend::{self, RecommendationResult, RecommendedStock};
```

- [ ] **Step 4: Add route in `router()` function**

Add after the `"/api/ask"` route:

```rust
        .route("/api/recommend", post(recommend_stocks))
```

- [ ] **Step 5: Add the handler and types** (append at end of file):

```rust
// ─── 板块推荐 ───

#[derive(Deserialize)]
struct RecommendRequest {
    sector: String,
    #[serde(default = "default_count")]
    count: usize,
}

fn default_count() -> usize { 3 }

#[derive(Serialize)]
struct RecommendResponse {
    sector: String,
    total: usize,
    recommendations: Vec<RecommendItem>,
}

#[derive(Serialize)]
struct RecommendItem {
    code: String,
    name: String,
    score: u32,
    price: f64,
    change_pct: f64,
    reason: String,
    action: String,
    risk_level: String,
    buy_price: Option<f64>,
    stop_loss: Option<f64>,
    target_price: Option<f64>,
}

async fn recommend_stocks(
    State(state): State<AppState>,
    Json(req): Json<RecommendRequest>,
) -> Result<Json<ApiResponse<RecommendResponse>>, StatusCode> {
    if req.sector.trim().is_empty() {
        return Ok(err("sector is required"));
    }

    let sector = req.sector.trim().to_string();
    let count = req.count.max(1).min(5);

    match recommend::run_recommend(
        &sector,
        count,
        &state.provider,
        &state.sector,
        state.news.as_deref(),
        state.llm.as_deref(),
    ).await {
        Ok(result) => {
            let items: Vec<RecommendItem> = result.recommendations.into_iter().map(|r| {
                RecommendItem {
                    code: r.code,
                    name: r.name,
                    score: r.score,
                    price: r.price,
                    change_pct: r.change_pct,
                    reason: r.reason,
                    action: r.action,
                    risk_level: r.risk_level,
                    buy_price: r.buy_price,
                    stop_loss: r.stop_loss,
                    target_price: r.target_price,
                }
            }).collect();

            Ok(ok(RecommendResponse {
                sector: result.sector,
                total: result.total,
                recommendations: items,
            }))
        }
        Err(e) => Ok(err(&e)),
    }
}
```

- [ ] **Step 6: Update `main.rs` serve initialization to include sector provider** (around line 155-159):

After the tickflow provider initialization, add:

```rust
                let sector = Arc::new(stock_ai::MultiSectorProvider::new(
                    reqwest::Client::builder()
                        .timeout(std::time::Duration::from_secs(30))
                        .build()
                        .expect("Failed to create HTTP client")
                ));
```

And add `sector` to the AppState construction:

```rust
                let state = stock_ai::web::AppState {
                    storage, provider, llm, news, tickflow, sector,
                };
```

- [ ] **Step 7: Verify compiles**

```bash
cargo check 2>&1
```

---

### Task 8: Add unit tests to `recommend.rs`

**Files:**
- Modify: `src/recommend.rs` (append tests)

- [ ] **Step 1: Add scoring unit tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{KLine, Quote};
    use crate::indicator::TechnicalIndicators;

    fn make_klines(prices: &[f64], volumes: &[f64]) -> Vec<KLine> {
        prices.iter().enumerate().map(|(i, &p)| KLine {
            code: "000001".into(),
            date: format!("2026-{:02}-{:02}", 1 + i as u32 / 30, 1 + i as u32 % 28),
            open: p * 0.99,
            high: p * 1.02,
            low: p * 0.98,
            close: p,
            volume: volumes[i],
            amount: None,
        }).collect()
    }

    #[test]
    fn test_score_bullish_stock() {
        // 多头排列：价格稳步上升
        let mut prices: Vec<f64> = (0..60).map(|i| 10.0 + i as f64 * 0.01).collect();
        let volumes: Vec<f64> = vec![1_000_000.0; 60];
        let klines = make_klines(&prices, &volumes);
        let indicators = TechnicalIndicators::from_klines(&klines);
        let quote = Quote {
            code: "000001".into(), name: "测试".into(),
            price: *prices.last().unwrap(),
            change: 0.0, change_percent: 0.0,
            volume: 1_000_000.0, amount: 10_000_000.0,
            high: 11.0, low: 10.0, open: 10.5, prev_close: 10.4,
        };

        let score = score_stock(&indicators, &quote);
        assert!(score >= 50, "多头排列应得较高分，实际: {}", score);
    }

    #[test]
    fn test_score_bearish_stock() {
        // 下跌趋势
        let mut prices: Vec<f64> = (0..60).map(|i| 20.0 - i as f64 * 0.02).collect();
        let volumes: Vec<f64> = vec![500_000.0; 60];
        let klines = make_klines(&prices, &volumes);
        let indicators = TechnicalIndicators::from_klines(&klines);
        let quote = Quote {
            code: "000002".into(), name: "测试2".into(),
            price: *prices.last().unwrap(),
            change: 0.0, change_percent: 0.0,
            volume: 500_000.0, amount: 5_000_000.0,
            high: 20.0, low: 18.0, open: 19.5, prev_close: 19.6,
        };

        let score = score_stock(&indicators, &quote);
        assert!(score < 60, "下跌趋势应得较低分，实际: {}", score);
    }

    #[test]
    fn test_score_ranges() {
        let prices: Vec<f64> = vec![10.0; 60];
        let volumes: Vec<f64> = vec![1_000_000.0; 60];
        let klines = make_klines(&prices, &volumes);
        let indicators = TechnicalIndicators::from_klines(&klines);
        let quote = Quote {
            code: "000003".into(), name: "测试3".into(),
            price: 10.0, change: 0.0, change_percent: 0.0,
            volume: 1_000_000.0, amount: 10_000_000.0,
            high: 10.0, low: 10.0, open: 10.0, prev_close: 10.0,
        };

        let score = score_stock(&indicators, &quote);
        assert!(score <= 100, "Score should not exceed 100: {}", score);
    }
}
```

- [ ] **Step 2: Run the tests**

```bash
cargo test recommend::tests -- --nocapture 2>&1
```

Expected: 3 tests pass.

- [ ] **Step 3: Fix any issues if tests fail, then re-run**

---

### Task 9: Add sector provider tests

**Files:**
- Modify: `src/data/sector.rs` (append tests)

- [ ] **Step 1: Add unit tests for sector code resolution**

```rust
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
```

- [ ] **Step 2: Run tests**

```bash
cargo test sector::tests -- --nocapture 2>&1
```

Expected: test passes.

---

### Task 10: Integration verification

- [ ] **Step 1: Run full compile check**

```bash
cargo check 2>&1
```

- [ ] **Step 2: Run all tests**

```bash
cargo test 2>&1
```

- [ ] **Step 3: Run clippy**

```bash
cargo clippy 2>&1
```

Expected: no errors. Warnings at most — fix any that are actionable.

- [ ] **Step 4: Verify CLI help shows the new command**

```bash
cargo run -- --help 2>&1
```

Expected: output includes `recommend` subcommand.

- [ ] **Step 5: Verify recommend help**

```bash
cargo run -- recommend --help 2>&1
```

Expected: shows `--sector`, `--count`, `-n` flags.

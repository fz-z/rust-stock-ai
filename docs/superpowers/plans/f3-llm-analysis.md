# F3 LLM 智能分析 实现计划

> **Goal:** 对接 OpenAI 兼容 LLM API，构建结构化分析 Prompt，JSON + Markdown 双格式解析。

**Architecture:** `LlmClient` 封装 chat/completions，`prompt.rs` 构建分析 Prompt（含技术指标 + K线 + 新闻）。`AnalysisResult::parse()` 先 JSON，失败回退 Markdown 正则。`pipeline.rs` 串联 行情→K线→新闻→Prompt→LLM→解析 全流程。

---

## Task 1: LLM 客户端

**Files:** `src/llm.rs`（新建）

- [ ] **Step 0: 添加依赖**

```bash
cargo add regex
```

- [ ] **Step 1: 在 lib.rs 声明模块**

```rust
pub mod data;
pub mod indicator;
pub mod llm;

pub use data::{KLine, MultiProvider, Quote, StockInfo};
pub use indicator::{TechnicalIndicators, MA, MACD, KDJ, RSI, BollingerBands, VolumeIndicator};
```

- [ ] **Step 2: 创建 src/llm.rs**

```rust
//! LLM 调用模块
use reqwest::Client;
use serde::{Deserialize, Serialize};
use thiserror::Error;
pub mod prompt;

#[derive(Error, Debug)]
pub enum LlmError {
    #[error("HTTP 请求失败: {0}")]
    RequestError(#[from] reqwest::Error),
    #[error("API 错误: {0}")]
    ApiError(String),
    #[error("解析响应失败: {0}")]
    ParseError(String),
    #[error("未配置 API Key")]
    NoApiKey,
}

#[derive(Debug, Clone)]
pub struct LlmConfig {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
}

impl LlmConfig {
    pub fn from_env() -> Option<Self> {
        let api_key = std::env::var("OPENAI_API_KEY").ok()?;
        Some(LlmConfig {
            api_key,
            base_url: std::env::var("OPENAI_BASE_URL").unwrap_or_else(|_| "https://api.openai.com/v1".into()),
            model: std::env::var("OPENAI_MODEL").unwrap_or_else(|_| "gpt-4o-mini".into()),
        })
    }
}

pub struct LlmClient { client: Client, pub config: LlmConfig }

impl LlmClient {
    pub fn new(config: LlmConfig) -> Self {
        Self { client: Client::builder().timeout(std::time::Duration::from_secs(120)).build().expect("client"), config }
    }

    pub async fn chat(&self, messages: Vec<Message>) -> Result<String, LlmError> {
        let url = format!("{}/chat/completions", self.config.base_url);
        let req = ChatRequest { model: &self.config.model, messages: &messages, temperature: 0.7 };
        let resp = self.client.post(&url).header("Authorization", format!("Bearer {}", self.config.api_key)).header("Content-Type", "application/json").json(&req).send().await?;
        if !resp.status().is_success() { return Err(LlmError::ApiError(format!("{} - {}", resp.status(), resp.text().await.unwrap_or_default()))); }
        let body: ChatResponse = resp.json().await?;
        body.choices.first().and_then(|c| c.message.content.clone()).ok_or(LlmError::ParseError("No content".into()))
    }

    pub async fn chat_simple(&self, prompt: &str) -> Result<String, LlmError> {
        self.chat(vec![Message { role: Role::User, content: prompt.to_string() }]).await
    }
}

#[derive(Debug, Serialize)] struct ChatRequest<'a> { model: &'a str, messages: &'a [Message], temperature: f32 }
#[derive(Debug, Clone, Serialize, Deserialize)] pub struct Message { pub role: Role, pub content: String }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "lowercase")] pub enum Role { System, User, Assistant }
#[derive(Debug, Deserialize)] struct ChatResponse { choices: Vec<Choice> }
#[derive(Debug, Deserialize)] struct Choice { message: ResponseMessage }
#[derive(Debug, Deserialize)] struct ResponseMessage { content: Option<String> }
```

- [ ] **Step 3: 编译验证**

```bash
cargo check
```

- [ ] **Step 4: Commit**

```bash
git add -A && git commit -m "feat: add OpenAI-compatible LLM client"
```

---

## Task 2: AnalysisResult 双格式解析

**File:** `src/llm.rs`（追加）

- [ ] **Step 1: 添加 AnalysisResult + 解析逻辑**

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisResult {
    pub code: String,
    pub name: String,
    pub summary: String,
    pub buy_price: Option<f64>,
    pub stop_loss: Option<f64>,
    pub target_price: Option<f64>,
    pub action: String,
    pub risk_level: String,
    pub analysis: String,
    #[serde(default)] pub raw_response: String,
    pub checklist: Vec<CheckItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckItem { pub name: String, pub status: String, pub note: Option<String> }

impl AnalysisResult {
    pub fn parse(code: &str, response: &str) -> Result<Self, LlmError> {
        // 1. JSON 优先
        if let Ok(mut r) = serde_json::from_str::<AnalysisResult>(response) {
            if r.raw_response.is_empty() { r.raw_response = response.to_string(); }
            return Ok(r);
        }
        // 2. Markdown 回退
        Self::parse_markdown(code, response)
    }

    fn parse_markdown(code: &str, response: &str) -> Result<Self, LlmError> {
        let text = response;
        let summary = Self::extract_section(text, &["一句话结论", "结论", "核心结论"]).unwrap_or_default();
        let buy_price = Self::extract_labeled_price(text, &["买入价", "买入点位"]);
        let stop_loss = Self::extract_labeled_price(text, &["止损价", "止损点位"]);
        let target_price = Self::extract_labeled_price(text, &["目标价", "目标点位"]);
        let mut action = Self::extract_section(text, &["操作建议", "建议"]).unwrap_or_default().trim().to_string();
        if action.is_empty() {
            if text.contains("买入") && !text.contains("暂不推荐") { action = "买入".into(); }
            else if text.contains("卖出") { action = "卖出".into(); }
            else if text.contains("观望") { action = "观望".into(); }
        }
        let risk_level = if text.contains("高风险") || text.contains("风险较高") { "高".into() }
            else if text.contains("低风险") || text.contains("风险较低") { "低".into() }
            else { "中".into() };
        let analysis = Self::extract_section(text, &["分析要点", "分析", "详细分析"]).unwrap_or_default();
        Ok(AnalysisResult { code: code.into(), name: code.into(), summary, buy_price, stop_loss, target_price, action, risk_level: risk_level.into(), analysis, raw_response: response.into(), checklist: vec![] })
    }

    fn extract_section(text: &str, headers: &[&str]) -> Option<String> {
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let t = line.trim().trim_matches('#').trim().trim_matches('*').trim();
            if headers.iter().any(|h| t.starts_with(h)) {
                return lines.iter().skip(i+1).find(|l| !l.trim().is_empty() && !l.trim().starts_with('#'))
                    .map(|l| l.trim().trim_matches('-').trim().trim_matches('*').trim().to_string());
            }
        }
        None
    }

    fn extract_labeled_price(text: &str, labels: &[&str]) -> Option<f64> {
        for line in text.lines() {
            let cleaned = line.trim().trim_matches('-').trim().trim_matches('*').trim();
            for label in labels {
                if let Some(rest) = cleaned.split_once(label) {
                    let vp = rest.1.trim().trim_matches(':').trim().trim_matches('：').trim().trim_matches('*').trim();
                    if let Ok(v) = vp.parse::<f64>() { return Some(v); }
                    if let Some(v) = Self::extract_price(vp) { return Some(v); }
                }
            }
        }
        None
    }

    fn extract_price(text: &str) -> Option<f64> {
        let cleaned = text.replace([',', '，', '¥', '$', '￥'], "").replace("元", "");
        let re = regex::Regex::new(r"(\d+\.?\d*)").ok()?;
        re.captures_iter(&cleaned).filter_map(|c| c[1].parse::<f64>().ok()).filter(|&v| v > 0.01 && v < 1_000_000.0).max_by(|a,b| a.partial_cmp(b).unwrap())
    }
}
```

- [ ] **Step 2: 添加单元测试**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_parse_json() {
        let json = r#"{"code":"600519","name":"茅台","summary":"建议买入","buy_price":1450.0,"stop_loss":1400.0,"target_price":1550.0,"action":"买入","risk_level":"低","analysis":"看好后市","raw_response":"","checklist":[]}"#;
        let r = AnalysisResult::parse("600519", json).unwrap();
        assert_eq!(r.buy_price, Some(1450.0));
        assert_eq!(r.action, "买入");
    }
    #[test]
    fn test_parse_markdown() {
        let md = "## 一句话结论\n建议观望\n## 买入价\n1450.00\n## 操作建议\n观望等待\n## 风险等级\n中";
        let r = AnalysisResult::parse("600519", md).unwrap();
        assert_eq!(r.buy_price, Some(1450.0));
        assert_eq!(r.action, "观望等待");
    }
}
```

```bash
cargo test llm::tests
```

Expected: 2 tests PASS.

- [ ] **Step 3: Commit**

```bash
git add -A && git commit -m "feat: add AnalysisResult with JSON+Markdown dual parsing"
```

---

## Task 3: Prompt 模板

**File:** `src/llm/prompt.rs`（新建）

- [ ] **Step 1: 创建 prompt.rs**

```rust
//! Prompt 模板
use crate::data::{KLine, Quote};
use crate::indicator::TechnicalIndicators;

pub fn build_analysis_prompt(code: &str, name: &str, quote: &Quote, klines: &[KLine], news_text: &str) -> String {
    let indicators = TechnicalIndicators::from_klines(klines);
    let indicator_text = format!(
        "MA(5,10,20): {:.2}, {:.2}, {:.2}\nMACD: DIF={:.4}, DEA={:.4}, MACD={:.4}\nKDJ: K={:.1}, D={:.1}, J={:.1}\nRSI(6,12): {:.1}, {:.1}\n布林带: 上轨={:.2}, 中轨={:.2}, 下轨={:.2}\n量比: {:.2}",
        indicators.ma.ma5, indicators.ma.ma10, indicators.ma.ma20,
        indicators.macd.dif, indicators.macd.dea, indicators.macd.macd,
        indicators.kdj.k, indicators.kdj.d, indicators.kdj.j,
        indicators.rsi.rsi6, indicators.rsi.rsi12,
        indicators.bb.upper, indicators.bb.middle, indicators.bb.lower,
        indicators.volume.volume_ratio
    );
    let klines_text = if klines.is_empty() { "无K线数据".into() } else {
        klines.iter().rev().take(30).map(|k| format!("{}  {:.2}  {:.2}  {:.2}  {:.2}  {:.0}", k.date, k.open, k.high, k.low, k.close, k.volume))
            .collect::<Vec<_>>().join("\n")
    };
    let news_section = if news_text.is_empty() || news_text == "暂无相关新闻" { String::new() }
        else { format!("## 相关新闻舆情\n{}\n\n> 请结合以上新闻舆情判断市场情绪和短期走势\n\n", news_text) };

    format!(r#"你是一位专业的股票分析师，擅长技术面、基本面以及新闻舆情综合分析。根据以下信息，给出专业的投资建议。

## 股票信息
- 代码: {}
- 名称: {}

## 实时行情
当前价格: {:.2}
涨跌: {:+.2} ({:+.2}%)
开盘: {:.2} / 最高: {:.2} / 最低: {:.2} / 昨收: {:.2}
成交量: {:.0} / 成交额: {:.0}

## 技术指标
{}

## 历史K线数据（最近30天）
{}

{}
## 分析要求

请严格按照以下格式输出分析结果：

### 一句话结论
[用一句话概括当前状态和操作建议，不超过30字]

### 关键价位
- 买入价: [具体价格或"暂不推荐"]
- 止损价: [具体价格或"暂不设置"]
- 目标价: [具体价格或"暂不设置"]

### 操作建议
[买入/卖出/观望 等]

### 风险等级
[低/中/高]

### 分析要点
[简述技术面、消息面和基本面分析逻辑，3-5条]

## 重要提醒
1. 严格遵循"严进策略"：不追高，乖离率>5%不买入
2. 只做趋势交易：MA5>MA10>MA20 多头排列才考虑买入
3. 买点偏好：缩量回踩MA5/MA10支撑的位置
4. 仅供参考，不构成投资建议

请直接输出分析结果，不要输出其他内容。"#,
        code, name, quote.price, quote.change, quote.change_percent,
        quote.open, quote.high, quote.low, quote.prev_close, quote.volume, quote.amount,
        indicator_text, klines_text, news_section)
}
```

- [ ] **Step 2: 编译验证**

```bash
cargo check
```

- [ ] **Step 3: Commit**

```bash
git add -A && git commit -m "feat: add structured analysis prompt template"
```

---

## Task 4: 共享分析流水线

**File:** `src/pipeline.rs`（新建）

- [ ] **Step 1: 在 lib.rs 声明 pipeline + news（预留）**

```rust
pub mod pipeline;
```

先在 pipeline.rs 中不依赖 news 模块：

```rust
//! 共享分析流水线 - CLI/Web/Bot 共用
use crate::data::{KLine, MultiProvider, Quote};
use crate::llm::prompt::build_analysis_prompt;
use crate::llm::{AnalysisResult, LlmClient};

pub struct AnalysisContext {
    pub result: AnalysisResult,
    pub quote: Quote,
    pub klines: Vec<KLine>,
}

pub async fn analyze_stock(
    code: &str,
    provider: &MultiProvider,
    llm: Option<&LlmClient>,
) -> Option<AnalysisContext> {
    // 1. 行情
    let quote = match provider.get_quote(code).await {
        Ok(q) => q,
        Err(e) => { tracing::error!("{} 行情失败: {}", code, e); return None; }
    };
    // 2. K线 (150天: 策略MA120 + LLM分析用近30天)
    let klines = provider.get_klines(code, 150).await.unwrap_or_default();
    // 3. Prompt + LLM
    let client = llm?;
    let prompt = build_analysis_prompt(code, &quote.name, &quote, &klines, "");
    let response = client.chat_simple(&prompt).await.ok()?;
    let result = AnalysisResult::parse(code, &response).ok()?;
    Some(AnalysisContext { result, quote, klines })
}
```

- [ ] **Step 2: 编译验证**

```bash
cargo check
```

Expected: 编译通过。analyze_stock 串联 行情→K线→Prompt→LLM→解析。

- [ ] **Step 3: Commit**

```bash
git add -A && git commit -m "feat: add shared analysis pipeline"
```

---

## Task 5: 更新 lib.rs 导出

```rust
pub mod data;
pub mod indicator;
pub mod llm;
pub mod pipeline;

pub use data::{KLine, MultiProvider, Quote, StockInfo};
pub use indicator::{TechnicalIndicators, MA, MACD, KDJ, RSI, BollingerBands, VolumeIndicator};
pub use llm::{AnalysisResult, LlmClient, LlmConfig, Message, Role};
pub use pipeline::{AnalysisContext, analyze_stock};
```

```bash
cargo check
git add -A && git commit -m "feat: wire up lib.rs exports for LLM and pipeline"
```

---

## Task 6: Bot 专用 Prompt 函数

**File:** `src/llm/prompt.rs`（追加）

这些函数为 F9 智能机器人提供对话系统提示词和数据上下文格式化。

- [ ] **Step 1: 追加 bot_system_prompt()**

```rust
pub fn bot_system_prompt(has_data: bool) -> String {
    let base = r#"你是一位专业的股票分析助手（Stock AI），通过企业微信为用户提供实时市场分析。

## 行为准则
- 专业可靠：基于提供的数据进行分析，不凭空猜测
- 简洁高效：回复控制在400字以内，适配手机阅读
- 亲和自然：使用流畅的中文，像专业顾问一样交流
- 风险意识：所有分析仅供参考，结尾附上风险提示
- 数据驱动：回答必须基于对话中提供的数据，引用具体数字
- 会利用你的知识来回答问题，需要在回答的最后附上参考来源

## 能力范围
- 技术面分析：均线形态、MACD/KDJ/RSI信号、布林带位置、量价关系
- 新闻解读：归纳舆情要点，标注利多/利空倾向
- 趋势判断：结合多指标判断短期趋势
- 价位分析：支撑位/压力位判断
- 操作建议：结合市场环境给出参考建议

## 回复格式
- 使用小标题分段（如"📊 技术面"、"📰 消息面"、"🎯 操作建议"）
- 关键数字用**加粗**
- 结尾统一加上"⚠️ 以上分析仅供参考，不构成投资建议""#;

    let data_rule = "\n\n## 当前数据\n\n你拥有以下实时数据，请充分使用它们回答用户问题：\n- 实时行情（现价、涨跌幅、开盘、最高最低等）\n- 技术指标（均线、MACD、KDJ、RSI、布林带、量比）\n- 近期K线数据\n- 相关新闻舆情";

    let no_data_rule = "\n\n## 当前状态\n\n暂时没有股票数据。你可以：\n- 回答投资知识问题\n- 解释技术指标和投资概念\n- 进行友好的日常交流\n- 如果用户询问具体股票，请建议他们发送股票代码（如 600519）";

    if has_data { format!("{}{}", base, data_rule) } else { format!("{}{}", base, no_data_rule) }
}
```

- [ ] **Step 2: 追加 bot_data_context()**

```rust
/// 将预取数据格式化为压缩上下文文本（注入系统提示词）
/// 目标长度 800-1200 字符
pub fn bot_data_context(
    code: &str, name: &str, quote: &crate::data::Quote,
    indicators: &crate::indicator::TechnicalIndicators,
    klines: &[crate::data::KLine], news_text: &str,
) -> String {
    let kline_summary = if klines.is_empty() { "无K线数据".to_string() } else {
        klines.iter().rev().take(5).map(|k| format!("{} O{:.2} H{:.2} L{:.2} C{:.2} V{:.0}", &k.date[k.date.len().saturating_sub(5)..], k.open, k.high, k.low, k.close, k.volume)).collect::<Vec<_>>().join("\n")
    };
    let news_summary = if news_text.is_empty() || news_text == "暂无相关新闻" { "暂无相关新闻".to_string() } else { news_text.chars().take(600).collect() };

    fn ma_trend(ma: &crate::indicator::MA) -> &'static str { if ma.is_bullish() { "多头排列" } else { "非多头" } }
    fn macd_lbl(m: &crate::indicator::MACD) -> &'static str { if m.macd > 0.0 { "红柱/多头" } else { "绿柱/空头" } }
    fn kdj_lbl(k: &crate::indicator::KDJ) -> &'static str { if k.is_overbought() { "超买区" } else if k.is_oversold() { "超卖区" } else { "正常" } }
    fn rsi_lbl(r: &crate::indicator::RSI) -> &'static str { if r.is_overbought() { "超买" } else if r.is_oversold() { "超卖" } else { "正常" } }
    fn vol_lbl(v: &crate::indicator::VolumeIndicator) -> &'static str { if v.is_increasing { "放量" } else { "缩量" } }

    format!(r#"## 当前分析标的

股票: {} {}
现价: {:.2} | 涨跌: {:+.2} ({:+.2}%) | 昨收: {:.2}
开盘: {:.2} | 最高: {:.2} | 最低: {:.2}
成交量: {:.0} | 成交额: {:.0}

### 技术指标
均线: MA5={:.2} MA10={:.2} MA20={:.2}（{}）
MACD: DIF={:.4} DEA={:.4} MACD柱={:.4}（{}）
KDJ: K={:.1} D={:.1} J={:.1}（{}）
RSI(6/12): {:.1}/{:.1}（{}）
布林带: 上轨={:.2} 中轨={:.2} 下轨={:.2}
量比: {:.2}（{}）

### 最近K线
{}

### 相关新闻
{}"#,
        code, name, quote.price, quote.change, quote.change_percent, quote.prev_close,
        quote.open, quote.high, quote.low, quote.volume, quote.amount,
        indicators.ma.ma5, indicators.ma.ma10, indicators.ma.ma20, ma_trend(&indicators.ma),
        indicators.macd.dif, indicators.macd.dea, indicators.macd.macd, macd_lbl(&indicators.macd),
        indicators.kdj.k, indicators.kdj.d, indicators.kdj.j, kdj_lbl(&indicators.kdj),
        indicators.rsi.rsi6, indicators.rsi.rsi12, rsi_lbl(&indicators.rsi),
        indicators.bb.upper, indicators.bb.middle, indicators.bb.lower,
        indicators.volume.volume_ratio, vol_lbl(&indicators.volume),
        kline_summary, news_summary)
}
```

- [ ] **Step 3: 编译验证**

```bash
cargo check
```

Expected: 编译通过。prompt.rs 函数可供 F9 wxbot 模块使用。

- [ ] **Step 4: Commit**

```bash
git add -A && git commit -m "feat: add bot system prompt and data context for smart bot"
```

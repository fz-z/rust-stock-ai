# F5 推送通知 实现计划

> **Goal:** 多渠道路透通知（企微/飞书/钉钉/自定义 Webhook），含富文本报告 + 大盘复盘。

**Architecture:** `Channel` 枚举据域名自动识别渠道。`NotifyClient` 按渠道分发。`format_rich_report()` 输出行情+指标+AI分析。

---

## Task 1: 渠道自动化 + 多格式发送

**File:** `src/notify.rs`（新建）

- [ ] **Step 1: lib.rs 声明 + 依赖**

```rust
pub mod notify;
```

- [ ] **Step 2: 创建 src/notify.rs**

```rust
//! 通知推送模块
use reqwest::Client;
use serde::Serialize;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum NotifyError {
    #[error("HTTP 请求失败: {0}")] RequestError(#[from] reqwest::Error),
    #[error("配置错误: {0}")] ConfigError(String),
    #[error("发送失败: {0}")] SendError(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel { Wechat, Feishu, Dingtalk, Custom }

impl Channel {
    pub fn from_url(url: &str) -> Option<Self> {
        if url.contains("qyapi.weixin.qq.com") { Some(Channel::Wechat) }
        else if url.contains("open.feishu.cn") { Some(Channel::Feishu) }
        else if url.contains("oapi.dingtalk.com") { Some(Channel::Dingtalk) }
        else { Some(Channel::Custom) }
    }
}

#[derive(Debug, Clone)]
pub struct NotifyConfig {
    pub webhook_url: String,
    pub channel: Channel,
    pub bearer_token: Option<String>,
}

impl NotifyConfig {
    pub fn from_env() -> Option<Self> {
        let url = std::env::var("WECHAT_WEBHOOK_URL")
            .or_else(|_| std::env::var("FEISHU_WEBHOOK_URL"))
            .or_else(|_| std::env::var("CUSTOM_WEBHOOK_URLS")).ok()?;
        let channel = Channel::from_url(&url)?;
        let bearer_token = std::env::var("CUSTOM_WEBHOOK_BEARER_TOKEN").ok();
        Some(NotifyConfig { webhook_url: url, channel, bearer_token })
    }
}

pub struct NotifyClient { client: Client, config: NotifyConfig }

impl NotifyClient {
    pub fn new(config: NotifyConfig) -> Self {
        Self { client: Client::builder().timeout(std::time::Duration::from_secs(30)).build().expect("client"), config }
    }

    pub async fn send_text(&self, text: &str) -> Result<(), NotifyError> {
        match self.config.channel {
            Channel::Wechat => self.send_wechat_text(text).await,
            Channel::Feishu => self.send_feishu_text(text).await,
            Channel::Dingtalk => self.send_dingtalk_text(text).await,
            Channel::Custom => self.send_custom_text(text).await,
        }
    }

    pub async fn send_markdown(&self, title: &str, text: &str) -> Result<(), NotifyError> {
        match self.config.channel {
            Channel::Wechat => self.send_wechat_text(text).await, // 企微插件不支持markdown
            Channel::Feishu => self.send_feishu_markdown(title, text).await,
            Channel::Dingtalk => self.send_dingtalk_markdown(title, text).await,
            Channel::Custom => self.send_custom_text(text).await,
        }
    }

    // ── 企微 ──
    async fn send_wechat_text(&self, text: &str) -> Result<(), NotifyError> {
        #[derive(Serialize)] struct R { msgtype: String, text: T } #[derive(Serialize)] struct T { content: String }
        let r = self.client.post(&self.config.webhook_url).json(&R { msgtype: "text".into(), text: T { content: text.into() } }).send().await?;
        if r.status().is_success() { Ok(()) } else { Err(NotifyError::SendError(format!("企微失败: {}", r.status()))) }
    }

    // ── 飞书 ──
    async fn send_feishu_text(&self, text: &str) -> Result<(), NotifyError> {
        #[derive(Serialize)] struct R { msg_type: String, content: T } #[derive(Serialize)] struct T { text: String }
        let r = self.client.post(&self.config.webhook_url).json(&R { msg_type: "text".into(), content: T { text: text.into() } }).send().await?;
        if r.status().is_success() { Ok(()) } else { Err(NotifyError::SendError(format!("飞书失败: {}", r.status()))) }
    }
    async fn send_feishu_markdown(&self, title: &str, text: &str) -> Result<(), NotifyError> {
        self.send_feishu_text(&format!("**{}**\n\n{}", title, text)).await
    }

    // ── 钉钉 ──
    async fn send_dingtalk_text(&self, text: &str) -> Result<(), NotifyError> {
        #[derive(Serialize)] struct R { msgtype: String, text: T } #[derive(Serialize)] struct T { content: String }
        let r = self.client.post(&self.config.webhook_url).json(&R { msgtype: "text".into(), text: T { content: text.into() } }).send().await?;
        if r.status().is_success() { Ok(()) } else { Err(NotifyError::SendError(format!("钉钉失败: {}", r.status()))) }
    }
    async fn send_dingtalk_markdown(&self, title: &str, text: &str) -> Result<(), NotifyError> {
        #[derive(Serialize)] struct R { msgtype: String, markdown: M } #[derive(Serialize)] struct M { title: String, text: String }
        let r = self.client.post(&self.config.webhook_url).json(&R { msgtype: "markdown".into(), markdown: M { title: title.into(), text: text.into() } }).send().await?;
        if r.status().is_success() { Ok(()) } else { Err(NotifyError::SendError(format!("钉钉失败: {}", r.status()))) }
    }

    // ── 自定义 ──
    async fn send_custom_text(&self, text: &str) -> Result<(), NotifyError> {
        let mut req = self.client.post(&self.config.webhook_url).header("Content-Type", "application/json");
        if let Some(ref t) = self.config.bearer_token { req = req.header("Authorization", format!("Bearer {}", t)); }
        #[derive(Serialize)] struct R { text: String }
        let r = req.json(&R { text: text.into() }).send().await?;
        if r.status().is_success() { Ok(()) } else { Err(NotifyError::SendError(format!("自定义失败: {}", r.status()))) }
    }
}
```

- [ ] **Step 3: 编译验证**

```bash
cargo check
```

- [ ] **Step 4: Commit**

```bash
git add -A && git commit -m "feat: add multi-channel notification client"
```

---

## Task 2: 富文本报告格式化

**File:** `src/notify.rs`（追加）

- [ ] **Step 1: 实现 format_rich_report + format_market_review**

```rust
use crate::data::{KLine, Quote};
use crate::indicator::TechnicalIndicators;
use crate::llm::AnalysisResult;

pub fn format_rich_report(code: &str, result: &AnalysisResult, quote: &Quote, klines: &[KLine]) -> String {
    let indicators = TechnicalIndicators::from_klines(klines);
    let mut msg = String::new();
    msg.push_str(&format!("📈 {} {}\n\n", code, quote.name));
    msg.push_str(&format!("【实时行情】\n现价 {:.2}  {:+.2}%  {:+.2}\n今开 {:.2}  最高 {:.2}  最低 {:.2}\n昨收 {:.2}  成交额 {:.0}万\n\n",
        quote.price, quote.change_percent, quote.change, quote.open, quote.high, quote.low, quote.prev_close, quote.amount / 10000.0));
    msg.push_str(&format!("【技术指标】\nMA: {:.2} {:.2} {:.2} [{}]\nMACD:{} KDJ:{} RSI:{} 量比:{:.1}\n布林: 上{:.2} 中{:.2} 下{:.2}\n\n",
        indicators.ma.ma5, indicators.ma.ma10, indicators.ma.ma20, if indicators.ma.is_bullish() { "多头排列" } else { "非多头" },
        if indicators.macd.macd > 0.0 { "红柱" } else { "绿柱" },
        if indicators.kdj.is_overbought() { "超买" } else if indicators.kdj.is_oversold() { "超卖" } else { "正常" },
        if indicators.rsi.is_overbought() { "超买" } else if indicators.rsi.is_oversold() { "超卖" } else { "正常" },
        indicators.volume.volume_ratio, indicators.bb.upper, indicators.bb.middle, indicators.bb.lower));
    msg.push_str(&format!("【AI分析】\n结论: {}\n", result.summary));
    let mut prices = vec![];
    if let Some(b) = result.buy_price { prices.push(format!("买入:{:.2}", b)); }
    if let Some(s) = result.stop_loss { prices.push(format!("止损:{:.2}", s)); }
    if let Some(t) = result.target_price { prices.push(format!("目标:{:.2}", t)); }
    if !prices.is_empty() { msg.push_str(&format!("价位: {}\n", prices.join(" | "))); }
    msg.push_str(&format!("操作: {} | 风险: {}\n", result.action, result.risk_level));
    if !result.analysis.is_empty() { msg.push_str(&format!("要点: {}\n", result.analysis.chars().take(120).collect::<String>())); }
    msg.push_str("\n—— 仅供参考，不构成投资建议 ——");
    msg
}

pub fn format_market_review(reviews: &[(String, String)]) -> String {
    let mut msg = String::from("📊 大盘复盘\n\n");
    for (market, content) in reviews { msg.push_str(&format!("【{}】\n{}\n\n", market, content)); }
    msg.push_str("---\n仅供参考，不构成投资建议");
    msg
}
```

- [ ] **Step 2: 更新 lib.rs 导出**

```rust
pub use notify::{NotifyClient, NotifyConfig, format_rich_report};
```

- [ ] **Step 3: Commit**

```bash
git add -A && git commit -m "feat: add rich report formatting and market review"
```

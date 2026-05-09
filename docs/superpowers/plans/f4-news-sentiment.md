# F4 新闻舆情 实现计划

> **Goal:** Anspire 新闻搜索 + 格式化注入 LLM Prompt。

---

## Task 1: NewsClient + 格式化

**File:** `src/news.rs`（新建）

- [ ] **Step 1: 在 lib.rs 声明 news 模块**

```rust
pub mod news;
```

- [ ] **Step 2: 创建 src/news.rs**

```rust
//! 新闻搜索模块
use reqwest::Client;
use serde::Deserialize;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum NewsError {
    #[error("HTTP 请求失败: {0}")]
    RequestError(#[from] reqwest::Error),
    #[error("API 错误: {0}")]
    ApiError(String),
    #[error("未配置 API Key")]
    NoApiKey,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewsItem {
    pub title: String,
    pub url: String,
    pub score: Option<f64>,
    pub date: Option<String>,
    pub content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SearchResponse { results: Option<Vec<NewsItem>> }

#[derive(Clone)]
pub struct NewsClient { client: Client, api_key: Option<String> }

impl NewsClient {
    pub fn new(client: Client) -> Self {
        let api_key = std::env::var("ANSPIRE_API_KEY").ok();
        if api_key.is_some() { tracing::info!("Anspire: API Key 已配置"); }
        Self { client, api_key }
    }

    pub async fn search_stock_news(&self, code: &str, name: &str, top_k: u8) -> Result<Vec<NewsItem>, NewsError> {
        let api_key = self.api_key.as_ref().ok_or(NewsError::NoApiKey)?;
        let query = format!("{} {} 股票 新闻", code, name);
        let resp = self.client.get("https://plugin.anspire.cn/api/ntsearch/search")
            .query(&[("query", &query), ("top_k", &top_k.to_string())])
            .header("Authorization", format!("Bearer {}", api_key))
            .header("Accept", "application/json").send().await?;
        if !resp.status().is_success() {
            return Err(NewsError::ApiError(format!("{} - {}", resp.status(), resp.text().await.unwrap_or_default())));
        }
        let body: SearchResponse = resp.json().await?;
        tracing::info!("Anspire: \"{}\" → {} 条新闻", query, body.results.as_ref().map(|r| r.len()).unwrap_or(0));
        Ok(body.results.unwrap_or_default())
    }
}

/// 格式化新闻为 Prompt 文本（每条最多 300 字）
pub fn format_news_for_prompt(news: &[NewsItem]) -> String { format_news_with_limit(news, 300) }

pub fn format_news_with_limit(news: &[NewsItem], max_chars: usize) -> String {
    if news.is_empty() { return "暂无相关新闻".to_string(); }
    news.iter().enumerate().map(|(i, item)| {
        let date = item.date.as_deref().unwrap_or("未知日期");
        let score = item.score.map(|s| format!("{:.2}", s)).unwrap_or_else(|| "N/A".to_string());
        let content = item.content.as_deref().unwrap_or("").chars().take(max_chars).collect::<String>();
        format!("{}. {} ({}) [相关度: {}]\n   来源: {}\n   摘要: {}\n", i+1, item.title, date, score, item.url, content)
    }).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_format_empty() { assert_eq!(format_news_for_prompt(&[]), "暂无相关新闻"); }
    #[test]
    fn test_format_with_content() {
        let n = vec![NewsItem { title: "茅台涨价".into(), url: "https://ex.com".into(), score: Some(0.95), date: Some("2026-04-26".into()), content: Some("提价20%".into()) }];
        let r = format_news_for_prompt(&n);
        assert!(r.contains("茅台涨价") && r.contains("0.95"));
    }
}
```

- [ ] **Step 3: 编译 + 测试**

```bash
cargo test news::tests
```

Expected: 2 tests PASS.

- [ ] **Step 4: 将 NewsClient 集成到 pipeline.rs**

更新 `analyze_stock` 签名接受 `Option<&NewsClient>`：

```rust
use crate::news::{format_news_for_prompt, NewsClient};

pub async fn analyze_stock(
    code: &str,
    provider: &MultiProvider,
    news: Option<&NewsClient>,
    llm: Option<&LlmClient>,
) -> Option<AnalysisContext> {
    // ... quote + klines ...
    let news_text = match news {
        Some(c) => match c.search_stock_news(code, &quote.name, 5).await {
            Ok(items) => format_news_for_prompt(&items),
            Err(e) => { tracing::warn!("新闻获取失败: {}", e); String::new() }
        },
        None => String::new(),
    };
    let prompt = build_analysis_prompt(code, &quote.name, &quote, &klines, &news_text);
    // ... LLM parse ...
}
```

- [ ] **Step 5: 更新 lib.rs 导出**

```rust
pub use news::{NewsClient, NewsItem, format_news_for_prompt};
```

- [ ] **Step 6: Commit**

```bash
git add -A && git commit -m "feat: add Anspire news client and pipeline integration"
```

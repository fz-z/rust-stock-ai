//! 新闻搜索模块
//!
//! 对接 Anspire 实时搜索引擎，获取股票相关新闻舆情，
//! 为 LLM 分析提供消息面参考。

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

/// 单条新闻结果
#[derive(Debug, Clone, Deserialize)]
pub struct NewsItem {
    pub title: String,
    pub url: String,
    pub score: Option<f64>,
    pub date: Option<String>,
    pub content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    results: Option<Vec<NewsItem>>,
}

/// Anspire 新闻搜索客户端
#[derive(Clone)]
pub struct NewsClient {
    client: Client,
    api_key: Option<String>,
}

impl NewsClient {
    pub fn new(client: Client) -> Self {
        let api_key = std::env::var("ANSPIRE_API_KEY").ok();
        if api_key.is_some() {
            tracing::info!("Anspire: API Key 已配置");
        }
        Self { client, api_key }
    }

    /// 搜索股票相关新闻
    pub async fn search_stock_news(
        &self,
        code: &str,
        name: &str,
        top_k: u8,
    ) -> Result<Vec<NewsItem>, NewsError> {
        let api_key = self.api_key.as_ref().ok_or(NewsError::NoApiKey)?;

        // 构建搜索 query，同时搜索代码和名称
        let query = format!("{} {} 股票 新闻", code, name);

        let response = self
            .client
            .get("https://plugin.anspire.cn/api/ntsearch/search")
            .query(&[("query", &query), ("top_k", &top_k.to_string())])
            .header("Authorization", format!("Bearer {}", api_key))
            .header("Accept", "application/json")
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(NewsError::ApiError(format!("{} - {}", status, text)));
        }

        let resp: SearchResponse = response.json().await?;
        let results = resp.results.unwrap_or_default();

        tracing::info!(
            "Anspire: 搜索 \"{}\" → {} 条新闻",
            query,
            results.len()
        );

        Ok(results)
    }
}

/// 将新闻结果格式化为 Prompt 可用的文本
pub fn format_news_for_prompt(news: &[NewsItem]) -> String {
    format_news_with_limit(news, 300)
}

/// 格式化新闻，可指定每条最大字符数
pub fn format_news_with_limit(news: &[NewsItem], max_chars: usize) -> String {
    if news.is_empty() {
        return String::from("暂无相关新闻");
    }

    let mut lines = vec![];
    for (i, item) in news.iter().enumerate() {
        let date = item.date.as_deref().unwrap_or("未知日期");
        let score = item.score.map(|s| format!("{:.2}", s)).unwrap_or_else(|| "N/A".to_string());
        let content = item
            .content
            .as_deref()
            .unwrap_or("")
            .chars()
            .take(max_chars)
            .collect::<String>();

        lines.push(format!(
            "{}. {} ({}) [相关度: {}]\n   来源: {}\n   摘要: {}\n",
            i + 1,
            item.title,
            date,
            score,
            item.url,
            content
        ));
    }

    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_news_for_prompt_empty() {
        let result = format_news_for_prompt(&[]);
        assert_eq!(result, "暂无相关新闻");
    }

    #[test]
    fn test_format_news_for_prompt_with_content() {
        let news = vec![NewsItem {
            title: "茅台涨价20%".to_string(),
            url: "https://example.com/1".to_string(),
            score: Some(0.95),
            date: Some("2026-04-26".to_string()),
            content: Some("贵州茅台今日宣布提价20%...".to_string()),
        }];

        let result = format_news_for_prompt(&news);
        assert!(result.contains("茅台涨价20%"));
        assert!(result.contains("2026-04-26"));
        assert!(result.contains("example.com"));
    }
}

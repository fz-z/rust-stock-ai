//! LLM 调用模块
//!
//! 支持 OpenAI 兼容 API（DeepSeek、Qwen、OpenAI 等）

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

/// LLM 提供商配置
#[derive(Debug, Clone)]
pub struct LlmConfig {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
}

impl LlmConfig {
    pub fn from_env() -> Option<Self> {
        use std::env;

        let api_key = env::var("OPENAI_API_KEY").ok()?;
        let base_url = env::var("OPENAI_BASE_URL")
            .unwrap_or_else(|_| "https://api.openai.com/v1".to_string());
        let model = env::var("OPENAI_MODEL")
            .unwrap_or_else(|_| "gpt-4o-mini".to_string());

        Some(LlmConfig {
            api_key,
            base_url,
            model,
        })
    }
}

/// LLM 客户端
pub struct LlmClient {
    client: Client,
    pub config: LlmConfig,
}

impl LlmClient {
    pub fn new(config: LlmConfig) -> Self {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .expect("Failed to create HTTP client");

        Self { client, config }
    }

    /// 调用 LLM 生成分析
    pub async fn chat(&self, messages: Vec<Message>) -> Result<String, LlmError> {
        let url = format!("{}/chat/completions", self.config.base_url);

        let request = ChatRequest {
            model: &self.config.model,
            messages: &messages,
            temperature: 0.7,
        };

        tracing::debug!("调用 LLM: {} @ {}", self.config.model, self.config.base_url);

        let response = self.client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.config.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            tracing::error!("LLM API 错误: {} - {}", status, text);
            return Err(LlmError::ApiError(format!("{} - {}", status, text)));
        }

        let resp: ChatResponse = response.json().await?;

        let content = resp.choices
            .first()
            .and_then(|c| c.message.content.as_ref())
            .map(|s| s.as_str())
            .ok_or_else(|| LlmError::ParseError("No content in response".to_string()))?;

        Ok(content.to_string())
    }

    /// 简单对话（单条消息）
    pub async fn chat_simple(&self, prompt: &str) -> Result<String, LlmError> {
        let messages = vec![Message {
            role: Role::User,
            content: prompt.to_string(),
        }];
        self.chat(messages).await
    }
}

// ============== API 类型 ==============

#[derive(Debug, Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: &'a [Message],
    temperature: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    #[serde(rename = "content")]
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: ResponseMessage,
}

#[derive(Debug, Deserialize)]
struct ResponseMessage {
    content: Option<String>,
}

// ============== 分析结果 ==============

/// 股票分析结果
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisResult {
    /// 股票代码
    pub code: String,
    /// 股票名称
    pub name: String,
    /// 一句话结论
    pub summary: String,
    /// 买入价
    pub buy_price: Option<f64>,
    /// 止损价
    pub stop_loss: Option<f64>,
    /// 目标价
    pub target_price: Option<f64>,
    /// 操作建议
    pub action: String,
    /// 风险等级
    pub risk_level: String,
    /// 详细分析
    pub analysis: String,
    /// LLM 原始响应全文（用于回溯排查）
    #[serde(default)]
    pub raw_response: String,
    /// 检查清单
    pub checklist: Vec<CheckItem>,
}

/// 检查清单项
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckItem {
    pub name: String,
    pub status: String, // "满足" / "注意" / "不满足"
    pub note: Option<String>,
}

impl AnalysisResult {
    /// 解析 LLM 响应为结构化结果
    pub fn parse(code: &str, response: &str) -> Result<Self, LlmError> {
        // 尝试 JSON 解析
        if let Ok(mut result) = serde_json::from_str::<AnalysisResult>(response) {
            if result.raw_response.is_empty() {
                result.raw_response = response.to_string();
            }
            return Ok(result);
        }

        // 尝试从 Markdown 解析
        Self::parse_markdown(code, response)
    }

    /// 从 Markdown 文本解析
    fn parse_markdown(code: &str, response: &str) -> Result<Self, LlmError> {
        let text = response;
        let raw_response = response.to_string();
        let checklist = Vec::new();

        let mut summary = Self::extract_section(text, &["一句话结论", "结论", "核心结论"])
            .unwrap_or_default();

        let buy_price = Self::extract_labeled_price(text, &["买入价", "买入点位"]);
        let stop_loss = Self::extract_labeled_price(text, &["止损价", "止损点位"]);
        let target_price = Self::extract_labeled_price(text, &["目标价", "目标点位"]);

        let mut action = Self::extract_section(text, &["操作建议", "建议"])
            .unwrap_or_default();
        // 清理 — 如果太短或只有 markdown 符号，重新匹配
        action = action.trim().to_string();
        if action.is_empty() {
            // 在整个文本中搜索 "买入" / "卖出" / "观望"
            if text.contains("买入") && !text.contains("暂不推荐") {
                action = "买入".to_string();
            } else if text.contains("卖出") {
                action = "卖出".to_string();
            } else if text.contains("观望") {
                action = "观望".to_string();
            }
        }

        // 提取风险等级
        let mut risk_level = "中等".to_string();
        if text.contains("低风险") || (text.contains("风险") && text.contains("较低")) {
            risk_level = "低".to_string();
        } else if text.contains("高风险") || (text.contains("风险") && text.contains("较高")) {
            risk_level = "高".to_string();
        } else if let Some(r) = Self::extract_section(text, &["风险等级"]) {
            if r.contains("低") { risk_level = "低".to_string(); }
            else if r.contains("高") { risk_level = "高".to_string(); }
            else if r.contains("中") { risk_level = "中".to_string(); }
        }

        let analysis = Self::extract_section(text, &["分析要点", "分析", "详细分析"])
            .unwrap_or_default();

        // 如果结论仍然是模板占位文本，从全文提取第一段有意义的文字
        if summary.is_empty() || summary.contains("一句话结论") || summary.contains("用一句话概括") {
            summary = text
                .lines()
                .map(|l| l.trim().trim_matches('#').trim().trim_matches('-').trim())
                .find(|l| l.len() > 15 && !l.starts_with('*') && !l.starts_with('['))
                .map(|s| s.chars().take(60).collect())
                .unwrap_or_else(|| "分析完成".to_string());
        }

        Ok(AnalysisResult {
            code: code.to_string(),
            name: code.to_string(),
            summary,
            buy_price,
            stop_loss,
            target_price,
            action,
            risk_level,
            analysis,
            raw_response,
            checklist,
        })
    }

    /// 从文本中提取某个 section 后面的第一段实质内容
    fn extract_section(text: &str, headers: &[&str]) -> Option<String> {
        let lines: Vec<&str> = text.lines().collect();

        for (i, line) in lines.iter().enumerate() {
            let trimmed = line.trim().trim_matches('#').trim().trim_matches('*').trim();
            if headers.iter().any(|h| trimmed.starts_with(h)) {
                // 取 header 之后第一个有内容的非空行
                for next_line in lines.iter().skip(i + 1) {
                    let next = next_line.trim();
                    if next.is_empty() || next.starts_with("---") {
                        continue;
                    }
                    // 跳过嵌套 header
                    if next.starts_with('#') {
                        return None;
                    }
                    // 清理 markdown 格式
                    let cleaned = next
                        .trim_matches('-').trim()
                        .trim_matches('*').trim()
                        .trim_matches('_').trim();
                    if !cleaned.is_empty() && cleaned.len() > 1 {
                        return Some(cleaned.to_string());
                    }
                }
            }
        }
        None
    }

    /// 从文本中提取带标签的价格，如 "买入价: 1450.00" 或 "- 买入价: ¥1450"
    fn extract_labeled_price(text: &str, labels: &[&str]) -> Option<f64> {
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let cleaned = line.trim().trim_matches('-').trim().trim_matches('*').trim();
            for label in labels {
                if let Some(rest) = cleaned.split_once(label) {
                    // rest.1 形如 ": 1450.00" 或 "：1450.00元" 或 "**：1450.00"（加粗残留）
                    let value_part = rest.1.trim().trim_matches(':').trim().trim_matches('：').trim().trim_matches('*').trim();
                    // 尝试直接解析
                    if let Ok(v) = value_part.parse::<f64>() {
                        return Some(v);
                    }
                    // 尝试用 regex 提取
                    if let Some(v) = Self::extract_price(value_part) {
                        return Some(v);
                    }
                    // 当前行没有数字，检查下一行（多行格式）
                    if let Some(next_line) = lines.get(i + 1) {
                        let next_cleaned = next_line.trim().trim_matches('-').trim().trim_matches('*').trim();
                        if let Ok(v) = next_cleaned.parse::<f64>() {
                            return Some(v);
                        }
                        if let Some(v) = Self::extract_price(next_cleaned) {
                            return Some(v);
                        }
                    }
                }
            }
        }
        None
    }

    /// 从文本中提取价格数值
    fn extract_price(text: &str) -> Option<f64> {
        // 去除货币符号和千位分隔符，避免 "¥1,450.00" 被错误解析为 1.0
        let cleaned = text.replace([',', '，', '¥', '$', '￥'], "").replace("元", "");
        let re = regex::Regex::new(r"(\d+\.?\d*)").ok()?;
        let mut best: Option<f64> = None;
        for cap in re.captures_iter(&cleaned) {
            if let Ok(v) = cap[1].parse::<f64>() {
                if v > 0.01 && v < 1_000_000.0 {
                    // 取最大值，避免 "1,450" 中匹配到截断的 "1"
                    best = Some(match best {
                        None => v,
                        Some(prev) => if v > prev { v } else { prev },
                    });
                }
            }
        }
        best
    }
}
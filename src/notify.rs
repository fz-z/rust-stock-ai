//! 通知推送模块
//!
//! 支持多种渠道：企业微信、飞书、钉钉、自定义 Webhook

use reqwest::Client;
use serde::Serialize;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum NotifyError {
    #[error("HTTP 请求失败: {0}")]
    RequestError(#[from] reqwest::Error),
    #[error("配置错误: {0}")]
    ConfigError(String),
    #[error("发送失败: {0}")]
    SendError(String),
}

/// 通知渠道类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Wechat,   // 企业微信
    Feishu,   // 飞书
    Dingtalk, // 钉钉
    Custom,   // 自定义 Webhook
}

impl Channel {
    pub fn from_url(url: &str) -> Option<Self> {
        if url.contains("qyapi.weixin.qq.com") {
            Some(Channel::Wechat)
        } else if url.contains("open.feishu.cn") {
            Some(Channel::Feishu)
        } else if url.contains("oapi.dingtalk.com") {
            Some(Channel::Dingtalk)
        } else {
            Some(Channel::Custom)
        }
    }
}

/// 通知配置
#[derive(Debug, Clone)]
pub struct NotifyConfig {
    pub webhook_url: String,
    pub channel: Channel,
    pub bearer_token: Option<String>,
}

impl NotifyConfig {
    /// 从环境变量加载
    pub fn from_env() -> Option<Self> {
        use std::env;

        let webhook_url = env::var("WECHAT_WEBHOOK_URL")
            .or_else(|_| env::var("FEISHU_WEBHOOK_URL"))
            .or_else(|_| env::var("CUSTOM_WEBHOOK_URLS"))
            .ok()?;

        let channel = Channel::from_url(&webhook_url)?;
        let bearer_token = env::var("CUSTOM_WEBHOOK_BEARER_TOKEN").ok();

        Some(NotifyConfig {
            webhook_url,
            channel,
            bearer_token,
        })
    }
}

/// 通知客户端
pub struct NotifyClient {
    client: Client,
    config: NotifyConfig,
}

impl NotifyClient {
    pub fn new(config: NotifyConfig) -> Self {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .expect("Failed to create HTTP client");

        Self { client, config }
    }

    /// 发送文本消息
    pub async fn send_text(&self, text: &str) -> Result<(), NotifyError> {
        match self.config.channel {
            Channel::Wechat => self.send_wechat_text(text).await,
            Channel::Feishu => self.send_feishu_text(text).await,
            Channel::Dingtalk => self.send_dingtalk_text(text).await,
            Channel::Custom => self.send_custom_text(text).await,
        }
    }

    /// 发送 Markdown 消息
    pub async fn send_markdown(&self, title: &str, text: &str) -> Result<(), NotifyError> {
        match self.config.channel {
            Channel::Wechat => self.send_wechat_markdown(text).await,
            Channel::Feishu => self.send_feishu_markdown(title, text).await,
            Channel::Dingtalk => self.send_dingtalk_markdown(title, text).await,
            Channel::Custom => self.send_custom_text(text).await,
        }
    }

    // ============== 企业微信 ==============

    async fn send_wechat_text(&self, text: &str) -> Result<(), NotifyError> {
        #[derive(Serialize)]
        struct WechatRequest {
            msgtype: String,
            text: WechatText,
        }

        #[derive(Serialize)]
        struct WechatText {
            content: String,
        }

        let request = WechatRequest {
            msgtype: "text".to_string(),
            text: WechatText {
                content: text.to_string(),
            },
        };

        let response = self.client
            .post(&self.config.webhook_url)
            .json(&request)
            .send()
            .await?;

        if response.status().is_success() {
            Ok(())
        } else {
            Err(NotifyError::SendError(format!(
                "企业微信发送失败: {}",
                response.status()
            )))
        }
    }

    async fn send_wechat_markdown(&self, text: &str) -> Result<(), NotifyError> {
        // 微信插件（个微）不支持 markdown 类型，统一用 text 发送
        self.send_wechat_text(text).await
    }

    // ============== 飞书 ==============

    async fn send_feishu_text(&self, text: &str) -> Result<(), NotifyError> {
        #[derive(Serialize)]
        struct FeishuRequest {
            msg_type: String,
            content: FeishuText,
        }

        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct FeishuText {
            text: String,
        }

        let request = FeishuRequest {
            msg_type: "text".to_string(),
            content: FeishuText {
                text: text.to_string(),
            },
        };

        let response = self.client
            .post(&self.config.webhook_url)
            .json(&request)
            .send()
            .await?;

        if response.status().is_success() {
            Ok(())
        } else {
            Err(NotifyError::SendError(format!(
                "飞书发送失败: {}",
                response.status()
            )))
        }
    }

    async fn send_feishu_markdown(&self, title: &str, text: &str) -> Result<(), NotifyError> {
        #[derive(Serialize)]
        struct FeishuRequest {
            msg_type: String,
            content: FeishuMarkdown,
        }

        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct FeishuMarkdown {
            text: String,
        }

        let content = format!("**{}**\n\n{}", title, text);

        let request = FeishuRequest {
            msg_type: "text".to_string(),
            content: FeishuMarkdown { text: content },
        };

        let response = self.client
            .post(&self.config.webhook_url)
            .json(&request)
            .send()
            .await?;

        if response.status().is_success() {
            Ok(())
        } else {
            Err(NotifyError::SendError(format!(
                "飞书发送失败: {}",
                response.status()
            )))
        }
    }

    // ============== 钉钉 ==============

    async fn send_dingtalk_text(&self, text: &str) -> Result<(), NotifyError> {
        #[derive(Serialize)]
        struct DingtalkRequest {
            msgtype: String,
            text: DingtalkText,
        }

        #[derive(Serialize)]
        struct DingtalkText {
            content: String,
        }

        let request = DingtalkRequest {
            msgtype: "text".to_string(),
            text: DingtalkText {
                content: text.to_string(),
            },
        };

        let response = self.client
            .post(&self.config.webhook_url)
            .json(&request)
            .send()
            .await?;

        if response.status().is_success() {
            Ok(())
        } else {
            Err(NotifyError::SendError(format!(
                "钉钉发送失败: {}",
                response.status()
            )))
        }
    }

    async fn send_dingtalk_markdown(&self, title: &str, text: &str) -> Result<(), NotifyError> {
        #[derive(Serialize)]
        struct DingtalkRequest {
            msgtype: String,
            markdown: DingtalkMarkdown,
        }

        #[derive(Serialize)]
        struct DingtalkMarkdown {
            title: String,
            text: String,
        }

        let request = DingtalkRequest {
            msgtype: "markdown".to_string(),
            markdown: DingtalkMarkdown {
                title: title.to_string(),
                text: text.to_string(),
            },
        };

        let response = self.client
            .post(&self.config.webhook_url)
            .json(&request)
            .send()
            .await?;

        if response.status().is_success() {
            Ok(())
        } else {
            Err(NotifyError::SendError(format!(
                "钉钉发送失败: {}",
                response.status()
            )))
        }
    }

    // ============== 自定义 Webhook ==============

    async fn send_custom_text(&self, text: &str) -> Result<(), NotifyError> {
        let mut request = self.client
            .post(&self.config.webhook_url)
            .header("Content-Type", "application/json");

        // 添加 Bearer Token（如果配置了）
        if let Some(ref token) = self.config.bearer_token {
            request = request.header("Authorization", format!("Bearer {}", token));
        }

        #[derive(Serialize)]
        struct CustomRequest {
            text: String,
        }

        let response = request
            .json(&CustomRequest {
                text: text.to_string(),
            })
            .send()
            .await?;

        if response.status().is_success() {
            Ok(())
        } else {
            Err(NotifyError::SendError(format!(
                "自定义 Webhook 发送失败: {}",
                response.status()
            )))
        }
    }
}

// ============== 报告格式化 ==============

use crate::data::{KLine, Quote};
use crate::indicator::TechnicalIndicators;
use crate::llm::AnalysisResult;
use crate::strategy::{self, MaBlossomConfig};

/// 丰富版报告（包含行情 + 技术指标 + 五线开花策略信号 + AI 分析）
pub fn format_rich_report(code: &str, result: &AnalysisResult, quote: &Quote, klines: &[KLine]) -> String {
    let indicators = TechnicalIndicators::from_klines(klines);
    let strategy_result = strategy::analyze(klines, &MaBlossomConfig::default());

    let mut msg = String::new();

    // ===== 标题 =====
    msg.push_str(&format!("📈 {} {}\n\n", code, quote.name));

    // ===== 实时行情 =====
    msg.push_str("【实时行情】\n");
    let change_emoji = if quote.change_percent >= 0.0 { "🔴" } else { "🟢" };
    msg.push_str(&format!(
        "{}现价 {:.2}  {:+.2}%  {:+.2}\n",
        change_emoji, quote.price, quote.change_percent, quote.change
    ));
    msg.push_str(&format!(
        "今开 {:.2}  最高 {:.2}  最低 {:.2}\n",
        quote.open, quote.high, quote.low
    ));
    msg.push_str(&format!("昨收 {:.2}  成交额 {:.0}万\n\n", quote.prev_close, quote.amount / 10000.0));

    // ===== 技术指标 =====
    msg.push_str("【技术指标】\n");
    let ma_trend = if indicators.ma.is_bullish() { "多头排列" } else { "非多头" };
    msg.push_str(&format!(
        "MA(5/10/20): {:.2} {:.2} {:.2} [{}]\n",
        indicators.ma.ma5, indicators.ma.ma10, indicators.ma.ma20, ma_trend
    ));

    let macd_dir = if indicators.macd.macd > 0.0 { "红柱" } else { "绿柱" };
    let kdj_state = if indicators.kdj.is_overbought() {
        "超买"
    } else if indicators.kdj.is_oversold() {
        "超卖"
    } else {
        "正常"
    };
    let rsi_state = if indicators.rsi.is_overbought() {
        "超买"
    } else if indicators.rsi.is_oversold() {
        "超卖"
    } else {
        "正常"
    };
    let vol_state = if indicators.volume.is_increasing { "放量" } else { "缩量" };
    msg.push_str(&format!(
        "MACD:{} KDJ:{} RSI:{} 量比:{:.1}[{}]\n",
        macd_dir, kdj_state, rsi_state, indicators.volume.volume_ratio, vol_state
    ));
    msg.push_str(&format!(
        "布林: 上{:.2} 中{:.2} 下{:.2}\n\n",
        indicators.bb.upper, indicators.bb.middle, indicators.bb.lower
    ));

    // ===== 五线开花策略 =====
    msg.push_str("【五线开花】\n");
    msg.push_str(&format!("形态: {}\n", strategy_result.pattern.label()));
    msg.push_str(&format!("均线粘合度: {:.1}%\n", strategy_result.spread_pct));
    if let Some(ref ma) = strategy_result.ma {
        msg.push_str(&format!(
            "MA10:{:.2} MA30:{:.2} MA60:{:.2} MA90:{:.2} MA120:{:.2}\n",
            ma.ma10, ma.ma30, ma.ma60, ma.ma90, ma.ma120
        ));
    }
    // 策略信号
    if let Some(ref signal) = strategy_result.latest_signal {
        match signal {
            strategy::Signal::Buy { price, reason, .. } => {
                msg.push_str(&format!("⚠️ 买入信号: {:.2} | {}\n", price, reason));
            }
            strategy::Signal::Sell { price, reason, .. } => {
                msg.push_str(&format!("⚠️ 卖出信号: {:.2} | {}\n", price, reason));
            }
        }
    } else {
        msg.push_str("→ 暂无买/卖信号\n");
    }
    msg.push('\n');

    // ===== AI 分析结论 =====
    msg.push_str("【AI分析】\n");
    msg.push_str(&format!("结论: {}\n", result.summary));

    // 关键价位（紧凑格式）
    let mut prices = Vec::new();
    if let Some(buy) = result.buy_price {
        prices.push(format!("买入:{:.2}", buy));
    }
    if let Some(stop) = result.stop_loss {
        prices.push(format!("止损:{:.2}", stop));
    }
    if let Some(target) = result.target_price {
        prices.push(format!("目标:{:.2}", target));
    }
    if !prices.is_empty() {
        msg.push_str(&format!("价位: {}\n", prices.join(" | ")));
    }

    msg.push_str(&format!("操作: {} | 风险: {}\n", result.action, result.risk_level));

    if !result.analysis.is_empty() {
        // 分析要点截断到 120 字，适配手机宽度
        let short: String = result.analysis.chars().take(120).collect();
        let analysis_text = if result.analysis.chars().count() > 120 {
            format!("{}...", short)
        } else {
            short
        };
        msg.push_str(&format!("要点: {}\n", analysis_text));
    }

    msg.push_str("\n—— 仅供参考，不构成投资建议 ——");

    msg
}

/// 格式化大盘复盘报告
pub fn format_market_review(reviews: &[(String, String)]) -> String {
    let mut msg = String::new();

    msg.push_str("📊 大盘复盘\n\n");

    for (market, content) in reviews {
        msg.push_str(&format!("【{}】\n{}\n\n", market, content));
    }

    msg.push_str("---");
    msg.push_str("\n仅供参考，不构成投资建议");

    msg
}
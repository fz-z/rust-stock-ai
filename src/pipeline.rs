//! 共享分析流水线
//!
//! CLI / Web / Bot 三种入口共用同一套分析流程和输出格式。

use crate::data::{KLine, MultiProvider, Quote};
use crate::llm::prompt::build_analysis_prompt;
use crate::llm::{AnalysisResult, LlmClient};
use crate::news::{format_news_for_prompt, NewsClient};

/// 一次完整分析的结果
pub struct AnalysisContext {
    pub result: AnalysisResult,
    pub quote: Quote,
    pub klines: Vec<KLine>,
}

/// 执行单只股票的完整分析流程
///
/// `progress`: 可选进度通道，用于 Bot 流式推送进度消息。CLI / Web 传 None 即可。
pub async fn analyze_stock(
    code: &str,
    provider: &MultiProvider,
    news: Option<&NewsClient>,
    llm: Option<&LlmClient>,
    progress: Option<&tokio::sync::mpsc::UnboundedSender<String>>,
) -> Option<AnalysisContext> {
    let send = |msg: &str| {
        if let Some(tx) = progress {
            let _ = tx.send(msg.to_string());
        }
    };

    send(&format!("正在获取 {} 行情...", code));

    // 1. 获取行情
    let quote = match provider.get_quote(code).await {
        Ok(q) => {
            tracing::info!("{} {} 现价: {:.2} ({:+.2}%)", code, q.name, q.price, q.change_percent);
            q
        }
        Err(e) => {
            tracing::error!("{} 获取行情失败: {}", code, e);
            send(&format!("获取 {} 行情失败: {}", code, e));
            return None;
        }
    };

    send(&format!(
        "{} {} 现价 {:.2} ({:+.2}%)\n正在获取K线数据...",
        code, quote.name, quote.price, quote.change_percent
    ));

    // 2. 获取K线（150天：策略MA120需要 + LLM分析用近期30天）
    let klines = match provider.get_klines(code, 150).await {
        Ok(k) => {
            tracing::info!("{} 获取K线: {} 条", code, k.len());
            k
        }
        Err(e) => {
            tracing::warn!("{} 获取K线失败: {}", code, e);
            vec![]
        }
    };

    send(&format!("K线数据: {} 条\n正在搜索新闻...", klines.len()));

    // 3. 获取新闻舆情
    let news_text = match news {
        Some(client) => match client.search_stock_news(code, &quote.name, 5).await {
            Ok(items) => {
                tracing::info!("{} 获取新闻: {} 条", code, items.len());
                format_news_for_prompt(&items)
            }
            Err(e) => {
                tracing::warn!("{} 获取新闻失败: {}", code, e);
                String::new()
            }
        },
        None => String::new(),
    };

    send("正在调用 AI 模型进行分析...");

    // 4. 构建 Prompt
    let prompt = build_analysis_prompt(code, &quote.name, &quote, &klines, &news_text);

    // 5. 调用 LLM
    let client = match llm {
        Some(c) => c,
        None => {
            tracing::warn!("未配置 LLM，跳过 AI 分析");
            send("未配置 LLM，无法进行 AI 分析");
            return None;
        }
    };

    match client.chat_simple(&prompt).await {
        Ok(response) => {
            tracing::info!("{} LLM 响应: {} 字", code, response.len());

            match AnalysisResult::parse(code, &response) {
                Ok(result) => {
                    tracing::info!("{} 结论: {} 操作: {} 风险: {}",
                        code, result.summary, result.action, result.risk_level);
                    Some(AnalysisContext { result, quote, klines })
                }
                Err(e) => {
                    tracing::warn!("{} 解析结果失败: {}", code, e);
                    send(&format!("分析完成但结果解析失败\n\n原始回复:\n{}",
                        &response[..response.len().min(500)]));
                    None
                }
            }
        }
        Err(e) => {
            tracing::error!("{} LLM 调用失败: {}", code, e);
            send(&format!("AI 分析失败: {}", e));
            None
        }
    }
}

//! Web 服务模块
//!
//! 提供 REST API 接口和静态前端页面。

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State, Query},
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;

use crate::data::sector::MultiSectorProvider;
use crate::data::tickflow::TickFlowProvider;
use crate::llm::{AnalysisResult, LlmClient};
use crate::news::{NewsClient, format_news_with_limit};
use crate::notify::{format_rich_report, NotifyClient, NotifyConfig};
use crate::pipeline::analyze_stock;
use crate::recommend;
use crate::storage::Storage;
use crate::MultiProvider;

#[derive(Clone)]
pub struct AppState {
    pub storage: Arc<Storage>,
    pub provider: Arc<MultiProvider>,
    pub llm: Option<Arc<LlmClient>>,
    pub news: Option<Arc<NewsClient>>,
    pub tickflow: Option<Arc<TickFlowProvider>>,
    pub sector: Arc<MultiSectorProvider>,
}

#[derive(Deserialize)]
struct AnalyzeQuery {
    code: String,
    #[serde(default)]
    dry_run: bool,
}

#[derive(Serialize)]
struct HistoryItem {
    id: i64,
    code: String,
    name: String,
    summary: String,
    buy_price: Option<f64>,
    stop_loss: Option<f64>,
    target_price: Option<f64>,
    action: String,
    risk_level: String,
    created_at: String,
}

#[derive(Serialize)]
struct AnalyzeResponse {
    code: String,
    name: String,
    price: f64,
    change: f64,
    change_percent: f64,
    summary: String,
    action: String,
    risk_level: String,
    buy_price: Option<f64>,
    stop_loss: Option<f64>,
    target_price: Option<f64>,
    news_count: usize,
    /// 富文本分析报告（与 CLI 推送格式一致）
    report: String,
}

#[derive(Serialize)]
struct ApiResponse<T: Serialize> {
    ok: bool,
    data: Option<T>,
    error: Option<String>,
}

fn ok<T: Serialize>(data: T) -> Json<ApiResponse<T>> {
    Json(ApiResponse { ok: true, data: Some(data), error: None })
}

fn err<T: Serialize>(msg: &str) -> Json<ApiResponse<T>> {
    Json(ApiResponse { ok: false, data: None, error: Some(msg.to_string()) })
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/history", get(list_history))
        .route("/api/history/{code}", get(filter_history))
        .route("/api/analyze", post(trigger_analyze))
        .route("/api/ask", post(ask_followup))
        .route("/api/recommend", post(recommend_stocks))
        .fallback_service(ServeDir::new("web"))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn health() -> &'static str { "ok" }

async fn list_history(
    State(state): State<AppState>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Json<ApiResponse<Vec<HistoryItem>>> {
    let limit: u32 = params.get("limit").and_then(|v| v.parse().ok()).unwrap_or(50);
    match state.storage.get_history(None, limit) {
        Ok(records) => ok(records.iter().map(|r| HistoryItem {
            id: r.id, code: r.code.clone(), name: r.name.clone(),
            summary: r.summary.clone(),
            buy_price: r.buy_price, stop_loss: r.stop_loss, target_price: r.target_price,
            action: r.action.clone(), risk_level: r.risk_level.clone(),
            created_at: r.created_at.clone(),
        }).collect()),
        Err(e) => err(&e.to_string()),
    }
}

async fn filter_history(
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Json<ApiResponse<Vec<HistoryItem>>> {
    match state.storage.get_history(Some(&code), 50) {
        Ok(records) => ok(records.iter().map(|r| HistoryItem {
            id: r.id, code: r.code.clone(), name: r.name.clone(),
            summary: r.summary.clone(),
            buy_price: r.buy_price, stop_loss: r.stop_loss, target_price: r.target_price,
            action: r.action.clone(), risk_level: r.risk_level.clone(),
            created_at: r.created_at.clone(),
        }).collect()),
        Err(e) => err(&e.to_string()),
    }
}

async fn trigger_analyze(
    State(state): State<AppState>,
    Query(params): Query<AnalyzeQuery>,
) -> Result<Json<ApiResponse<AnalyzeResponse>>, StatusCode> {
    let code = params.code.trim().to_string();
    if code.is_empty() {
        return Ok(err("code is required"));
    }

    // 获取行情（dry_run 模式也需要）
    let quote = match state.provider.get_quote(&code).await {
        Ok(q) => q,
        Err(e) => return Ok(err(&format!("获取行情失败: {}", e))),
    };

    // dry_run 模式：仅返回行情摘要
    if params.dry_run {
        let result = AnalysisResult {
            code: code.clone(), name: quote.name.clone(),
            summary: format!("{} {} {:+.2}%", quote.name, quote.price, quote.change_percent),
            buy_price: None, stop_loss: None, target_price: None,
            action: "dry_run".into(), risk_level: "-".into(),
            analysis: String::new(), raw_response: String::new(), checklist: vec![],
        };
        return Ok(ok(AnalyzeResponse {
            code: result.code,
            name: result.name,
            price: quote.price,
            change: quote.change,
            change_percent: quote.change_percent,
            summary: result.summary,
            action: result.action,
            risk_level: result.risk_level,
            buy_price: result.buy_price,
            stop_loss: result.stop_loss,
            target_price: result.target_price,
            news_count: 0,
            report: format!("{} {} {:.2} ({:+.2}%) - dry_run 模式", quote.name, quote.name, quote.price, quote.change_percent),
        }));
    }

    // 使用共享流水线执行完整分析
    let ctx = match analyze_stock(
        &code,
        &state.provider,
        state.news.as_deref(),
        state.llm.as_deref(),
        None, // Web 不需要进度流
    ).await {
        Some(c) => c,
        None => return Ok(err("分析失败，请检查日志")),
    };

    // 保存到数据库
    let _ = state.storage.save_analysis(&code, &ctx.result);

    // 生成富文本报告
    let report = format_rich_report(&code, &ctx.result, &ctx.quote, &ctx.klines);

    // 推送通知（与 CLI 一致的富文本格式）
    if let Some(cfg) = NotifyConfig::from_env() {
        let notifier = NotifyClient::new(cfg);
        let title = format!("{} 分析", &code);
        match notifier.send_markdown(&title, &report).await {
            Ok(_) => tracing::info!("通知已推送: {}", &code),
            Err(e) => tracing::warn!("通知推送失败: {}", e),
        }
    }

    Ok(ok(AnalyzeResponse {
        code: ctx.result.code,
        name: ctx.result.name,
        price: ctx.quote.price,
        change: ctx.quote.change,
        change_percent: ctx.quote.change_percent,
        summary: ctx.result.summary,
        action: ctx.result.action,
        risk_level: ctx.result.risk_level,
        buy_price: ctx.result.buy_price,
        stop_loss: ctx.result.stop_loss,
        target_price: ctx.result.target_price,
        news_count: 0, // 由流水线内部处理
        report,
    }))
}

// ─── 追问 / 对话 ───

#[derive(Deserialize)]
struct AskRequest {
    code: String,
    question: String,
}

#[derive(Serialize)]
struct AskResponse {
    answer: String,
    quote: String,
}

async fn ask_followup(
    State(state): State<AppState>,
    Json(req): Json<AskRequest>,
) -> Result<Json<ApiResponse<AskResponse>>, StatusCode> {
    let code = req.code.trim().to_string();
    let question = req.question.trim().to_string();
    if code.is_empty() || question.is_empty() {
        return Ok(err("code and question are required"));
    }

    // 获取实时数据作为上下文
    let quote = match state.provider.get_quote(&code).await {
        Ok(q) => q,
        Err(e) => return Ok(err(&format!("获取行情失败: {}", e))),
    };

    let klines = state.provider.get_klines(&code, 30).await.unwrap_or_default();

    // 拉取更多新闻（10条），每条最多 500 字
    let news_text = match &state.news {
        Some(nc) => match nc.search_stock_news(&code, &quote.name, 10).await {
            Ok(items) => format_news_with_limit(&items, 500),
            Err(_) => String::new(),
        },
        None => String::new(),
    };
    let has_news = !news_text.is_empty() && news_text != "暂无相关新闻";

    let indicators = crate::indicator::TechnicalIndicators::from_klines(&klines);
    let kline_summary: String = klines.iter().rev().take(5).map(|k| {
        format!("{} O:{} H:{} L:{} C:{} V:{:.0}",
            k.date, k.open, k.high, k.low, k.close, k.volume)
    }).collect::<Vec<_>>().join("\n");

    // 构建对话 Prompt — 对新闻类问题特别强调总结摘要
    let news_task = if has_news {
        "如果用户问的是新闻/舆情/消息面相关问题，请对上述新闻进行归纳总结，提炼出 3-5 条关键要点，标注利多/利空倾向。"
    } else { "" };

    let prompt = format!(
        r#"你是一位专业的股票分析师。根据以下实时数据，回答用户的问题。

## 股票: {} ({})
当前价: {:.2}  涨跌: {:+.2}%  成交: {:.0}

## 技术指标
MA5:{:.2} MA10:{:.2} MA20:{:.2}
MACD DIF:{:.4} DEA:{:.4} 柱:{:.4}
KDJ K:{:.1} D:{:.1} J:{:.1}
RSI6:{:.1} RSI12:{:.1}

## 最近5日K线
{}

## 相关新闻
{}

## 用户问题
{}

{}
请直接回答，字数控制在300字以内。"#,
        code, quote.name,
        quote.price, quote.change_percent, quote.volume,
        indicators.ma.ma5, indicators.ma.ma10, indicators.ma.ma20,
        indicators.macd.dif, indicators.macd.dea, indicators.macd.macd,
        indicators.kdj.k, indicators.kdj.d, indicators.kdj.j,
        indicators.rsi.rsi6, indicators.rsi.rsi12,
        kline_summary,
        if has_news { &news_text } else { "暂无" },
        question,
        news_task,
    );

    let answer = match &state.llm {
        Some(client) => match client.chat_simple(&prompt).await {
            Ok(resp) => resp,
            Err(e) => return Ok(err(&format!("LLM 调用失败: {}", e))),
        },
        None => "未配置 LLM，无法回答问题。请配置 OPENAI_API_KEY。".to_string(),
    };

    Ok(ok(AskResponse {
        answer,
        quote: format!("{} {:.2} ({:+.2}%)", quote.name, quote.price, quote.change_percent),
    }))
}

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
        Arc::clone(&state.provider),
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

# F8 Web 服务 实现计划

> **Goal:** Axum REST API + 单页面静态前端，与 CLI 共享分析流水线。

---

## Task 1: Axum 框架 + API 端点

**Files:** `src/web.rs`（新建），`Cargo.toml`（追加依赖）

- [ ] **Step 1: 添加依赖**

```bash
cargo add axum
cargo add tower-http --features cors,fs
```

- [ ] **Step 2: lib.rs 声明**

```rust
pub mod web;
```

- [ ] **Step 3: 创建 src/web.rs**

```rust
//! Web 服务模块
use std::sync::Arc;
use axum::{Json, Router, extract::{Path, State, Query}, http::StatusCode, routing::{get, post}};
use serde::{Deserialize, Serialize};
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;
use crate::data::MultiProvider;
use crate::llm::{LlmClient, AnalysisResult};
use crate::news::NewsClient;
use crate::notify::{format_rich_report, NotifyClient, NotifyConfig};
use crate::pipeline::analyze_stock;
use crate::storage::Storage;

#[derive(Clone)]
pub struct AppState {
    pub storage: Arc<Storage>,
    pub provider: Arc<MultiProvider>,
    pub llm: Option<Arc<LlmClient>>,
    pub news: Option<Arc<NewsClient>>,
}

#[derive(Serialize)] struct ApiResponse<T: Serialize> { ok: bool, data: Option<T>, error: Option<String> }
fn ok<T: Serialize>(data: T) -> Json<ApiResponse<T>> { Json(ApiResponse { ok: true, data: Some(data), error: None }) }
fn err<T: Serialize>(msg: &str) -> Json<ApiResponse<T>> { Json(ApiResponse { ok: false, data: None, error: Some(msg.to_string()) }) }

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/history", get(list_history))
        .route("/api/history/{code}", get(filter_history))
        .route("/api/analyze", post(trigger_analyze))
        .route("/api/ask", post(ask_followup))
        .fallback_service(ServeDir::new("web"))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn health() -> &'static str { "ok" }

#[derive(Serialize)] struct HistoryItem { id: i64, code: String, name: String, summary: String, buy_price: Option<f64>, stop_loss: Option<f64>, target_price: Option<f64>, action: String, risk_level: String, created_at: String }

async fn list_history(State(state): State<AppState>, Query(params): Query<std::collections::HashMap<String, String>>) -> Json<ApiResponse<Vec<HistoryItem>>> {
    let limit = params.get("limit").and_then(|v| v.parse().ok()).unwrap_or(50);
    match state.storage.get_history(None, limit) {
        Ok(records) => ok(records.iter().map(|r| HistoryItem { id: r.id, code: r.code.clone(), name: r.name.clone(), summary: r.summary.clone(), buy_price: r.buy_price, stop_loss: r.stop_loss, target_price: r.target_price, action: r.action.clone(), risk_level: r.risk_level.clone(), created_at: r.created_at.clone() }).collect()),
        Err(e) => err(&e.to_string()),
    }
}

async fn filter_history(State(state): State<AppState>, Path(code): Path<String>) -> Json<ApiResponse<Vec<HistoryItem>>> {
    match state.storage.get_history(Some(&code), 50) {
        Ok(records) => ok(records.iter().map(|r| HistoryItem { id: r.id, code: r.code.clone(), name: r.name.clone(), summary: r.summary.clone(), buy_price: r.buy_price, stop_loss: r.stop_loss, target_price: r.target_price, action: r.action.clone(), risk_level: r.risk_level.clone(), created_at: r.created_at.clone() }).collect()),
        Err(e) => err(&e.to_string()),
    }
}

#[derive(Deserialize)] struct AnalyzeQuery { code: String, #[serde(default)] dry_run: bool }
#[derive(Serialize)] struct AnalyzeResponse { code: String, name: String, price: f64, change: f64, change_percent: f64, summary: String, action: String, risk_level: String, buy_price: Option<f64>, stop_loss: Option<f64>, target_price: Option<f64>, news_count: usize, report: String }

async fn trigger_analyze(State(state): State<AppState>, Query(params): Query<AnalyzeQuery>) -> Result<Json<ApiResponse<AnalyzeResponse>>, StatusCode> {
    let code = params.code.trim().to_string();
    if code.is_empty() { return Ok(err("code is required")); }
    let quote = match state.provider.get_quote(&code).await { Ok(q) => q, Err(e) => return Ok(err(&format!("行情失败: {}", e))) };
    if params.dry_run {
        return Ok(ok(AnalyzeResponse { code: code.clone(), name: quote.name.clone(), price: quote.price, change: quote.change, change_percent: quote.change_percent, summary: "dry_run".into(), action: "dry_run".into(), risk_level: "-".into(), buy_price: None, stop_loss: None, target_price: None, news_count: 0, report: format!("{} {} {:.2} ({:+.2}%)", quote.name, quote.price, quote.change_percent) }));
    }
    let ctx = match analyze_stock(&code, &state.provider, state.news.as_deref(), state.llm.as_deref()).await { Some(c) => c, None => return Ok(err("分析失败")) };
    let _ = state.storage.save_analysis(&code, &ctx.result);
    let report = format_rich_report(&code, &ctx.result, &ctx.quote, &ctx.klines);
    // 推送通知
    if let Some(cfg) = NotifyConfig::from_env() { let _ = NotifyClient::new(cfg).send_markdown(&format!("{} 分析", &code), &report).await; }
    Ok(ok(AnalyzeResponse { code: ctx.result.code, name: ctx.result.name, price: ctx.quote.price, change: ctx.quote.change, change_percent: ctx.quote.change_percent, summary: ctx.result.summary, action: ctx.result.action, risk_level: ctx.result.risk_level, buy_price: ctx.result.buy_price, stop_loss: ctx.result.stop_loss, target_price: ctx.result.target_price, news_count: 0, report }))
}

#[derive(Deserialize)] struct AskRequest { code: String, question: String }
#[derive(Serialize)] struct AskResponse { answer: String, quote: String }

async fn ask_followup(State(state): State<AppState>, Json(req): Json<AskRequest>) -> Result<Json<ApiResponse<AskResponse>>, StatusCode> {
    let (code, question) = (req.code.trim().to_string(), req.question.trim().to_string());
    if code.is_empty() || question.is_empty() { return Ok(err("code and question are required")); }
    let quote = match state.provider.get_quote(&code).await { Ok(q) => q, Err(e) => return Ok(err(&format!("行情失败: {}", e))) };
    let klines = state.provider.get_klines(&code, 30).await.unwrap_or_default();
    let llm = match &state.llm { Some(c) => c, None => return Ok(err("未配置 LLM")) };
    let indicators = crate::indicator::TechnicalIndicators::from_klines(&klines);
    let kline_summary: String = klines.iter().rev().take(5).map(|k| format!("{} O:{:.2} H:{:.2} L:{:.2} C:{:.2} V:{:.0}", k.date, k.open, k.high, k.low, k.close, k.volume)).collect::<Vec<_>>().join("\n");
    let prompt = format!(r#"你是一位专业的股票分析师。根据以下数据回答用户问题。
股票: {} ({})  现价: {:.2}  涨跌: {:+.2}%
均线: MA5={:.2} MA10={:.2} MA20={:.2} | MACD DIF={:.4} DEA={:.4} | KDJ K={:.1} D={:.1} | RSI6={:.1} RSI12={:.1}
最近K线:\n{}\n\n用户问题: {}\n请直接回答，控制在300字以内。"#,
        code, quote.name, quote.price, quote.change_percent, indicators.ma.ma5, indicators.ma.ma10, indicators.ma.ma20, indicators.macd.dif, indicators.macd.dea, indicators.kdj.k, indicators.kdj.d, indicators.rsi.rsi6, indicators.rsi.rsi12, kline_summary, question);
    let answer = llm.chat_simple(&prompt).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(ok(AskResponse { answer, quote: format!("{} {:.2} ({:+.2}%)", quote.name, quote.price, quote.change_percent) }))
}
```

- [ ] **Step 4: 编译验证**

```bash
cargo check
```

Expected: 编译成功。

---

## Task 2: 前端静态页面

**File:** `web/index.html`（新建）

- [ ] **Step 1: mkdir web && 创建 index.html**

```bash
mkdir -p web
```

写入 `web/index.html`（与现有 index.html 内容一致，约 180 行）。

- [ ] **Step 2: 更新 main.rs 的 Serve 命令**

```rust
Some(Commands::Serve { port }) => {
    let state = stock_ai::web::AppState { storage, provider, llm, news };
    let app = stock_ai::web::router(state);
    let addr = format!("0.0.0.0:{}", port);
    tracing::info!("Web 服务: http://{}", addr);
    axum::serve(tokio::net::TcpListener::bind(&addr).await?, app).await?;
}
```

- [ ] **Step 3: 浏览器验证**

```bash
cargo run -- serve
open http://localhost:8080
```

Expected: 页面加载，可输入代码触发分析。

- [ ] **Step 4: Commit**

```bash
git add -A && git commit -m "feat: add Axum REST API and web dashboard"
```

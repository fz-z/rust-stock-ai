# F9 智能机器人双向交互 实现计划

> **Goal:** 企微智能机器人 WebSocket 长连接，本地分析、双向实时消息、流式回复、断线重连。

**Architecture:** `tokio-tungstenite` 建立 WS → `aibot_subscribe` 认证 → 消息循环处理 `aibot_msg_callback`。4 种对话模式：纯代码→全量分析、代码+问题→数据+LLM、无代码有活跃标的→追问刷新、无代码无标的→通用聊天。`ConversationManager` 管理多用户会话状态。

---

## Task 1: 消息结构 + Bot 框架

**File:** `src/wxbot.rs`（新建）

- [ ] **Step 1: 添加依赖**

```bash
cargo add tokio-tungstenite --features native-tls
cargo add futures-util
cargo add uuid --features v4
```

- [ ] **Step 2: lib.rs 声明**

```rust
pub mod wxbot;
```

- [ ] **Step 3: 创建 src/wxbot.rs — 消息类型 + 类型别名**

```rust
//! 企业微信智能机器人 WebSocket 长连接
use std::sync::Arc;
use std::time::Duration;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Mutex;
use tokio_tungstenite::{connect_async, tungstenite::Message as WsMessage};

mod conversation;
use conversation::ConversationManager;
use crate::data::MultiProvider;
use crate::indicator::TechnicalIndicators;
use crate::llm::prompt::{bot_data_context, bot_system_prompt};
use crate::llm::{LlmClient, Message, Role};
use crate::news::{format_news_for_prompt, NewsClient};
use crate::notify::format_rich_report;
use crate::pipeline::analyze_stock;
use crate::storage::Storage;

#[derive(Serialize)]
struct WsRequest { cmd: String, headers: WsHeaders, body: serde_json::Value }

#[derive(Serialize, Deserialize, Clone, Debug)]
struct WsHeaders { req_id: String }

#[derive(Deserialize, Debug)]
struct WsResponse {
    #[serde(default)] headers: Option<WsHeaders>,
    #[serde(default)] errcode: Option<i32>,
    #[serde(default)] errmsg: Option<String>,
    #[serde(default)] cmd: Option<String>,
    #[serde(default)] body: Option<serde_json::Value>,
}

#[derive(Deserialize, Debug, Default)] #[allow(dead_code)]
struct CallbackBody {
    msgid: Option<String>, #[serde(default)] chattype: Option<String>,
    #[serde(default)] msgtype: Option<String>, #[serde(default)] text: Option<CallbackText>,
    #[serde(default)] eventtype: Option<String>, #[serde(default)] from: Option<CallbackUser>,
}
#[derive(Deserialize, Debug, Default)] struct CallbackText { #[serde(default)] content: Option<String> }
#[derive(Deserialize, Debug, Default)] #[allow(dead_code)] struct CallbackUser { #[serde(default)] userid: Option<String> }

type WsSender = Arc<Mutex<futures_util::stream::SplitSink<tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>, WsMessage>>>;
```

- [ ] **Step 4: WxBot struct + new**

```rust
pub struct WxBot {
    bot_id: String, secret: String,
    provider: Arc<MultiProvider>, llm: Option<Arc<LlmClient>>,
    news: Option<Arc<NewsClient>>, storage: Option<Arc<Storage>>,
    conversations: tokio::sync::Mutex<ConversationManager>,
}

impl WxBot {
    pub fn new(bot_id: String, secret: String, provider: Arc<MultiProvider>, llm: Option<Arc<LlmClient>>, news: Option<Arc<NewsClient>>, storage: Option<Arc<Storage>>) -> Self {
        Self { bot_id, secret, provider, llm, news, storage, conversations: tokio::sync::Mutex::new(ConversationManager::new()) }
    }
```

- [ ] **Step 5: Commit**

```bash
git add -A && git commit -m "feat: add WxBot struct and WebSocket message types"
```

---

## Task 2: 连接 + 消息循环 + 分发

**File:** `src/wxbot.rs`（追加）

- [ ] **Step 1: run() + connect_and_serve()**

```rust
    /// 启动机器人，断线自动重连
    pub async fn run(&self) {
        loop {
            match self.connect_and_serve().await {
                Ok(()) => tracing::info!("WxBot: 正常关闭"),
                Err(e) => { tracing::error!("WxBot: 断开: {}, 5秒后重连...", e); tokio::time::sleep(Duration::from_secs(5)).await; }
            }
        }
    }

    async fn connect_and_serve(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let url = "wss://openws.work.weixin.qq.com";
        let (ws_stream, _) = connect_async(url).await?;
        tracing::info!("WxBot: WebSocket 已连接");
        let (write, mut read) = ws_stream.split();
        let write: WsSender = Arc::new(Mutex::new(write));

        // 订阅认证
        let sub_req_id = uuid::Uuid::new_v4().to_string();
        let sub = serde_json::to_string(&WsRequest { cmd: "aibot_subscribe".into(), headers: WsHeaders { req_id: sub_req_id.clone() }, body: json!({"bot_id": self.bot_id, "secret": self.secret}) })?;
        write.lock().await.send(WsMessage::Text(sub)).await?;
        tracing::info!("WxBot: 已发送订阅请求");

        // 心跳 30s
        let hb_writer = write.clone();
        let heartbeat = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let ping = serde_json::to_string(&WsRequest { cmd: "ping".into(), headers: WsHeaders { req_id: uuid::Uuid::new_v4().to_string() }, body: json!({}) });
                if let Ok(p) = ping { if hb_writer.lock().await.send(WsMessage::Text(p)).await.is_err() { break; } }
            }
        });

        // 消息循环
        while let Some(msg) = read.next().await {
            match msg {
                Ok(WsMessage::Text(text)) => self.dispatch(&text.to_string(), &write).await,
                Ok(WsMessage::Ping(data)) => { let _ = write.lock().await.send(WsMessage::Pong(data)).await; }
                Ok(WsMessage::Close(_)) => { tracing::warn!("WxBot: 服务端关闭"); break; }
                Err(e) => { tracing::error!("WxBot: 读取错误: {}", e); break; }
                _ => {}
            }
        }
        heartbeat.abort();
        Ok(())
    }
```

- [ ] **Step 2: dispatch()**

```rust
    async fn dispatch(&self, raw: &str, write: &WsSender) {
        let resp: WsResponse = match serde_json::from_str(raw) { Ok(r) => r, Err(_) => return };
        let Some(cmd) = &resp.cmd else {
            if let Some(ref ec) = resp.errcode {
                if *ec == 0 { tracing::info!("WxBot: 订阅成功"); }
                else { tracing::warn!("WxBot: 错误 errcode={}, errmsg={:?}", ec, resp.errmsg); }
            }
            return;
        };
        match cmd.as_str() {
            "aibot_msg_callback" => {
                let req_id = resp.headers.as_ref().map(|h| h.req_id.clone()).unwrap_or_default();
                self.handle_message(&req_id, &resp, write).await;
            }
            "aibot_event_callback" => {
                let req_id = resp.headers.as_ref().map(|h| h.req_id.clone()).unwrap_or_default();
                self.handle_event(&req_id, &resp, write).await;
            }
            _ => tracing::debug!("WxBot: 未知 cmd: {}", cmd),
        }
    }
```

- [ ] **Step 3: Commit**

```bash
git add -A && git commit -m "feat: add WxBot WebSocket connect and message dispatch loop"
```

---

## Task 3: 消息处理 — 4 种模式

**File:** `src/wxbot.rs`（追加约 350 行）

- [ ] **Step 1: handle_message — 入口路由**

```rust
    async fn handle_message(&self, req_id: &str, resp: &WsResponse, write: &WsSender) {
        let body: CallbackBody = match &resp.body { Some(b) => serde_json::from_value(b.clone()).unwrap_or_default(), None => return };
        let text = body.text.as_ref().and_then(|t| t.content.as_deref()).unwrap_or("").trim().to_string();
        if text.is_empty() { return; }
        let user_id = body.from.as_ref().and_then(|u| u.userid.as_deref()).unwrap_or("anonymous");
        tracing::info!("WxBot: [{user_id}] {}", &text[..text.len().min(100)]);

        let code = extract_stock_code(&text);
        if let Some(code) = code {
            let is_pure = text.trim().eq_ignore_ascii_case(&code) || text.trim().len() <= code.len() + 2;
            if is_pure { self.run_analysis(req_id, &code, write).await; }
            else { self.handle_stock_conversation(req_id, user_id, &code, &text, write).await; }
        } else {
            let can = { let mgr = self.conversations.lock().await; let conv = mgr.get_or_create(user_id); conv.active_code.is_some() && conv.is_data_fresh(mgr.data_ttl()) };
            if can { self.handle_followup_conversation(req_id, user_id, &text, write).await; }
            else { self.handle_general_chat(req_id, user_id, &text, write).await; }
        }
    }
```

- [ ] **Step 2: handle_event — enter_chat 欢迎语**

```rust
    async fn handle_event(&self, req_id: &str, resp: &WsResponse, write: &WsSender) {
        let body: CallbackBody = match &resp.body { Some(b) => serde_json::from_value(b.clone()).unwrap_or_default(), None => return };
        if body.eventtype.as_deref() == Some("enter_chat") {
            self.send_text(req_id, "欢迎使用 Stock AI 智能分析助手！\n\n我可以帮你：\n• 分析股票行情（直接发送代码如 600519）\n• 查看技术面（支撑位、压力位、均线形态）\n• 解读新闻舆情\n• 判断买卖时机\n• 回答投资知识问题\n\n发送股票代码开始对话吧！", write).await;
        }
    }
```

- [ ] **Step 3: run_analysis — 完整分析+流式进度**

```rust
    async fn run_analysis(&self, req_id: &str, code: &str, write: &WsSender) {
        let stream_id = uuid::Uuid::new_v4().to_string();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let fw = write.clone(); let fr = req_id.to_string(); let fs = stream_id.clone();
        let forward = tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                let req = WsRequest { cmd: "aibot_respond_msg".into(), headers: WsHeaders { req_id: fr.clone() },
                    body: json!({"msgtype":"stream","stream":{"id":&fs,"finish":false,"content":msg}}) };
                if let Ok(s) = serde_json::to_string(&req) { if fw.lock().await.send(WsMessage::Text(s)).await.is_err() { break; } }
            }
        });
        let ctx = analyze_stock(code, &self.provider, self.news.as_deref(), self.llm.as_deref(), Some(&tx)).await;
        drop(tx); let _ = forward.await;
        match ctx {
            Some(ctx) => {
                if let Some(ref s) = self.storage { let _ = s.save_analysis(code, &ctx.result); }
                let msg = format_rich_report(code, &ctx.result, &ctx.quote, &ctx.klines);
                self.send_stream_response(req_id, &stream_id, &msg, write).await;
            }
            None => { self.send_stream(req_id, &stream_id, true, "", write).await; }
        }
    }
```

- [ ] **Step 4: 三种对话模式**

`handle_stock_conversation`（代码+问题→数据+LLM）、`handle_followup_conversation`（追问→刷新→LLM）、`handle_general_chat`（通用→LLM无数据上下文）
——完整代码见现有 `src/wxbot.rs` 第 300-542 行。

- [ ] **Step 5: Commit**

```bash
git add -A && git commit -m "feat: add 4-mode message handling (analysis/stock-chat/followup/general)"
```

---

## Task 4: 发送辅助 + 代码提取 + 文本拆分

**File:** `src/wxbot.rs`（追加约 150 行）

- [ ] **Step 1: send_text / send_stream / send_raw / send_stream_response**

```rust
    async fn send_text(&self, req_id: &str, text: &str, write: &WsSender) {
        let req = WsRequest { cmd: "aibot_respond_msg".into(), headers: WsHeaders { req_id: req_id.to_string() },
            body: json!({"msgtype":"text","text":{"content":text}}) };
        self.send_raw(&req, write).await;
    }
    async fn send_stream(&self, req_id: &str, stream_id: &str, finish: bool, text: &str, write: &WsSender) {
        let mut body = json!({"msgtype":"stream","stream":{"id":stream_id,"finish":finish,"content":text}});
        if finish { body["stream"]["feedback"] = json!({"id": stream_id}); }
        let req = WsRequest { cmd: "aibot_respond_msg".into(), headers: WsHeaders { req_id: req_id.to_string() }, body };
        self.send_raw(&req, write).await;
    }
    async fn send_raw(&self, req: &WsRequest, write: &WsSender) {
        let Ok(s) = serde_json::to_string(req) else { return };
        if let Err(e) = write.lock().await.send(WsMessage::Text(s)).await { tracing::error!("WxBot: 发送失败: {}", e); }
    }
    /// 分段流式发送（>1800字时按句子边界拆分，分片间 300ms 间隔）
    async fn send_stream_response(&self, req_id: &str, stream_id: &str, text: &str, write: &WsSender) {
        let max = 1800usize;
        if text.chars().count() <= max { self.send_stream(req_id, stream_id, true, text, write).await; return; }
        let chunks = split_text_for_stream(text, max);
        let last = chunks.len().saturating_sub(1);
        for (i, c) in chunks.into_iter().enumerate() {
            self.send_stream(req_id, stream_id, i == last, &c, write).await;
            if i != last { tokio::time::sleep(Duration::from_millis(300)).await; }
        }
    }
```

- [ ] **Step 2: extract_stock_code — 正则识别 A股/港股/美股代码**

```rust
fn extract_stock_code(text: &str) -> Option<String> {
    let a = regex::Regex::new(r"(?i)\b(60\d{4}|00\d{4}|30\d{4})\b").unwrap();
    if let Some(c) = a.find(text) { return Some(c.as_str().to_string()); }
    let hk = regex::Regex::new(r"(?i)\b(hk\d{4,5})\b").unwrap();
    if let Some(c) = hk.find(text) { return Some(c.as_str().to_uppercase().to_string()); }
    let us_stop = ["A","I","AI","LLM","API","CEO","IT","OK","US","HK"];
    let us = regex::Regex::new(r"\b([A-Z]{2,5})\b").unwrap();
    if let Some(c) = us.find(&text.to_uppercase()) { let s = c.as_str(); if !us_stop.contains(&s) { return Some(s.to_string()); } }
    None
}
```

- [ ] **Step 3: split_text_for_stream — 按段落/句子边界拆分**

完整代码见现有 `src/wxbot.rs` 第 700-764 行（约 65 行）。

- [ ] **Step 4: Commit**

```bash
git add -A && git commit -m "feat: add stream response splitting and stock code extraction"
```

---

## Task 5: ConversationManager 多用户会话

**File:** `src/wxbot/conversation.rs`（新建）

- [ ] **Step 1: 创建 conversation.rs**

```rust
//! 多轮对话状态管理
use std::collections::HashMap;
use std::time::{Duration, Instant};
use crate::llm::Message;

#[derive(Debug, Clone)]
pub struct Conversation {
    pub history: Vec<Message>,
    pub active_code: Option<String>,
    pub active_name: Option<String>,
    pub last_data_fetch: Option<Instant>,
    pub last_activity: Instant,
}

impl Conversation {
    pub fn new() -> Self { Self { history: Vec::new(), active_code: None, active_name: None, last_data_fetch: None, last_activity: Instant::now() } }
    pub fn add_turn(&mut self, user_msg: String, assistant_msg: String) {
        self.history.push(Message { role: crate::llm::Role::User, content: user_msg });
        self.history.push(Message { role: crate::llm::Role::Assistant, content: assistant_msg });
        if self.history.len() > 20 { self.history.drain(0..self.history.len() - 20); }
        self.last_activity = Instant::now();
    }
    pub fn set_active_stock(&mut self, code: String, name: String) { self.active_code = Some(code); self.active_name = Some(name); self.last_data_fetch = Some(Instant::now()); }
    pub fn is_data_fresh(&self, ttl: Duration) -> bool { self.last_data_fetch.map(|t| t.elapsed() < ttl).unwrap_or(false) }
}

pub struct ConversationManager {
    conversations: HashMap<String, Conversation>,
    data_ttl: Duration,    // 数据缓存5分钟
    session_ttl: Duration, // 会话过期30分钟
}

impl ConversationManager {
    pub fn new() -> Self { Self { conversations: HashMap::new(), data_ttl: Duration::from_secs(300), session_ttl: Duration::from_secs(1800) } }
    pub fn get_or_create(&mut self, user_id: &str) -> &mut Conversation {
        let expired = self.conversations.get(user_id).map(|c| c.last_activity.elapsed() >= self.session_ttl).unwrap_or(false);
        if expired { self.conversations.remove(user_id); }
        self.conversations.entry(user_id.to_string()).or_insert_with(Conversation::new)
    }
    pub fn data_ttl(&self) -> Duration { self.data_ttl }
}
```

- [ ] **Step 2: 编译验证**

```bash
cargo check
```

- [ ] **Step 3: 在 main.rs Bot 命令中集成**

```rust
Some(Commands::Bot) => {
    let bot_id = config.wx_bot_id.ok_or_else(|| anyhow::anyhow!("WX_BOT_ID 未配置"))?;
    let secret = config.wx_bot_secret.ok_or_else(|| anyhow::anyhow!("WX_BOT_SECRET 未配置"))?;
    let bot = stock_ai::wxbot::WxBot::new(bot_id, secret, provider, llm, news, Some(storage));
    bot.run().await;
    Ok(())
}
```

- [ ] **Step 4: Commit**

```bash
git add -A && git commit -m "feat: add multi-user conversation manager with TTL"
```

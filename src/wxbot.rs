//! 企业微信智能机器人 WebSocket 长连接模块
//!
//! 用户在企业微信/个微中发消息 → 回调到 stock-ai → LLM 分析 → 流式回复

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

// ─── WebSocket 消息结构 ───

#[derive(Serialize)]
struct WsRequest {
    cmd: String,
    headers: WsHeaders,
    body: serde_json::Value,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct WsHeaders {
    req_id: String,
}

/// 服务端推送的通用响应/回调
#[derive(Deserialize, Debug)]
struct WsResponse {
    #[serde(default)]
    headers: Option<WsHeaders>,
    #[serde(default)]
    errcode: Option<i32>,
    #[serde(default)]
    errmsg: Option<String>,
    #[serde(default)]
    cmd: Option<String>,
    #[serde(default)]
    body: Option<serde_json::Value>,
}

/// aibot_msg_callback / aibot_event_callback 的 body
#[derive(Deserialize, Debug, Default)]
#[allow(dead_code)]
struct CallbackBody {
    msgid: Option<String>,
    #[serde(default)]
    chattype: Option<String>,
    #[serde(default)]
    msgtype: Option<String>,
    #[serde(default)]
    text: Option<CallbackText>,
    #[serde(default)]
    eventtype: Option<String>,
    #[serde(default)]
    from: Option<CallbackUser>,
}

#[derive(Deserialize, Debug, Default)]
struct CallbackText {
    #[serde(default)]
    content: Option<String>,
}

#[derive(Deserialize, Debug, Default)]
#[allow(dead_code)]
struct CallbackUser {
    #[serde(default)]
    userid: Option<String>,
}

// ─── 类型别名 ───

type WsSender = Arc<Mutex<futures_util::stream::SplitSink<
    tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    WsMessage,
>>>;

// ─── Bot ───

pub struct WxBot {
    bot_id: String,
    secret: String,
    provider: Arc<MultiProvider>,
    llm: Option<Arc<LlmClient>>,
    news: Option<Arc<NewsClient>>,
    storage: Option<Arc<Storage>>,
    conversations: tokio::sync::Mutex<ConversationManager>,
}

impl WxBot {
    pub fn new(
        bot_id: String,
        secret: String,
        provider: Arc<MultiProvider>,
        llm: Option<Arc<LlmClient>>,
        news: Option<Arc<NewsClient>>,
        storage: Option<Arc<Storage>>,
    ) -> Self {
        Self { bot_id, secret, provider, llm, news, storage, conversations: tokio::sync::Mutex::new(ConversationManager::new()) }
    }

    /// 启动机器人，自动重连
    pub async fn run(&self) {
        loop {
            match self.connect_and_serve().await {
                Ok(()) => tracing::info!("WxBot: 正常关闭"),
                Err(e) => {
                    tracing::error!("WxBot: 连接断开: {}, 5秒后重连...", e);
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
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
        let sub = serde_json::to_string(&WsRequest {
            cmd: "aibot_subscribe".into(),
            headers: WsHeaders { req_id: sub_req_id.clone() },
            body: json!({"bot_id": self.bot_id, "secret": self.secret}),
        })?;
        write.lock().await.send(WsMessage::Text(sub)).await?;
        tracing::info!("WxBot: 已发送订阅请求");

        // 心跳任务
        let heartbeat_writer = write.clone();
        let heartbeat = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let ping_req = serde_json::to_string(&WsRequest {
                    cmd: "ping".into(),
                    headers: WsHeaders { req_id: uuid::Uuid::new_v4().to_string() },
                    body: json!({}),
                });
                if let Ok(ping) = ping_req {
                    if heartbeat_writer.lock().await
                        .send(WsMessage::Text(ping)).await.is_err()
                    {
                        break;
                    }
                }
            }
        });

        // 消息循环
        while let Some(msg) = read.next().await {
            match msg {
                Ok(WsMessage::Text(text)) => {
                    let text_str = text.to_string();
                    self.dispatch(&text_str, &write).await;
                }
                Ok(WsMessage::Ping(data)) => {
                    let _ = write.lock().await.send(WsMessage::Pong(data)).await;
                }
                Ok(WsMessage::Close(_)) => {
                    tracing::warn!("WxBot: 服务端关闭连接");
                    break;
                }
                Err(e) => {
                    tracing::error!("WxBot: 读取错误: {}", e);
                    break;
                }
                _ => {}
            }
        }

        heartbeat.abort();
        Ok(())
    }

    async fn dispatch(&self, raw: &str, write: &WsSender) {
        let resp: WsResponse = match serde_json::from_str(raw) {
            Ok(r) => r,
            Err(_) => return,
        };

        let Some(cmd) = &resp.cmd else {
            if let Some(ref errcode) = resp.errcode {
                if *errcode == 0 {
                    tracing::info!("WxBot: 订阅成功");
                } else {
                    // 可能是订阅失败，也可能是 aibot_respond_msg 返回的错误
                    tracing::warn!("WxBot: 收到错误响应: errcode={}, errmsg={:?}, raw={}", errcode, resp.errmsg, &raw[..raw.len().min(300)]);
                }
            }
            return;
        };

        match cmd.as_str() {
            "aibot_msg_callback" => {
                let req_id = resp.headers.as_ref()
                    .map(|h| h.req_id.clone())
                    .unwrap_or_default();
                self.handle_message(&req_id, &resp, write).await;
            }
            "aibot_event_callback" => {
                let req_id = resp.headers.as_ref()
                    .map(|h| h.req_id.clone())
                    .unwrap_or_default();
                self.handle_event(&req_id, &resp, write).await;
            }
            _ => {
                tracing::debug!("WxBot: 未知 cmd: {}", cmd);
            }
        }
    }

    /// 处理消息回调
    async fn handle_message(&self, req_id: &str, resp: &WsResponse, write: &WsSender) {
        let body: CallbackBody = match &resp.body {
            Some(b) => serde_json::from_value(b.clone()).unwrap_or_default(),
            None => return,
        };

        let text = body.text
            .as_ref()
            .and_then(|t| t.content.as_deref())
            .unwrap_or("")
            .trim()
            .to_string();

        if text.is_empty() {
            return;
        }

        let user_id = body.from
            .as_ref()
            .and_then(|u| u.userid.as_deref())
            .unwrap_or("anonymous");

        tracing::info!("WxBot: [{user_id}] 收到消息: {}", &text[..text.len().min(100)]);

        // 提取股票代码
        let code = extract_stock_code(&text);

        if let Some(code) = code {
            // 检查是否仅为纯代码（无其他问题），若是则走完整分析
            let is_pure_code = text.trim().eq_ignore_ascii_case(&code)
                || text.trim().len() <= code.len() + 2; // 如"600519 "带少量空格
            if is_pure_code {
                self.run_analysis(req_id, &code, write).await;
                return;
            }
            self.handle_stock_conversation(req_id, user_id, &code, &text, write).await;
        } else {
            // 无代码：检查是否有活跃标的可追问
            let can_followup = {
                let mut mgr = self.conversations.lock().await;
                let data_ttl = mgr.data_ttl();
                let conv = mgr.get_or_create(user_id);
                conv.active_code.is_some() && conv.is_data_fresh(data_ttl)
            };
            if can_followup {
                self.handle_followup_conversation(req_id, user_id, &text, write).await;
            } else {
                self.handle_general_chat(req_id, user_id, &text, write).await;
            }
        }
    }

    /// 处理事件回调（进入会话时发送欢迎语）
    async fn handle_event(&self, req_id: &str, resp: &WsResponse, write: &WsSender) {
        let body: CallbackBody = match &resp.body {
            Some(b) => serde_json::from_value(b.clone()).unwrap_or_default(),
            None => return,
        };

        if body.eventtype.as_deref() == Some("enter_chat") {
            self.send_text(req_id,
                "欢迎使用 Stock AI 智能分析助手！\n\n我可以帮你：\n• 分析股票行情（直接发送代码如 600519）\n• 查看技术面（支撑位、压力位、均线形态）\n• 解读新闻舆情（\"最近有什么利好\"）\n• 判断买卖时机（\"现在适合买入吗\"）\n• 回答投资知识问题\n\n发送股票代码开始对话吧！",
                write,
            ).await;
        }
    }

    /// 有股票代码 + 用户提问 → 预取数据 → LLM 自由回答
    async fn handle_stock_conversation(
        &self,
        req_id: &str,
        user_id: &str,
        code: &str,
        user_text: &str,
        write: &WsSender,
    ) {
        let stream_id = uuid::Uuid::new_v4().to_string();

        // 读取会话状态，判断是否需要重新获取数据
        let (need_fetch, cached_name) = {
            let mut mgr = self.conversations.lock().await;
            let data_ttl = mgr.data_ttl();
            let conv = mgr.get_or_create(user_id);
            let need = conv.active_code.as_deref() != Some(code)
                || !conv.is_data_fresh(data_ttl);
            let name = conv.active_name.clone().unwrap_or_default();
            (need, name)
        };

        let (_quote_name, data_context) = if need_fetch {
            self.send_stream(req_id, &stream_id, false, &format!("正在获取 {} 数据...", code), write).await;

            let quote = match self.provider.get_quote(code).await {
                Ok(q) => q,
                Err(e) => {
                    self.send_stream(req_id, &stream_id, true,
                        &format!("获取 {} 行情失败: {}", code, e), write).await;
                    return;
                }
            };
            let quote_name = quote.name.clone();

            let klines = self.provider.get_klines(code, 30).await.unwrap_or_default();

            let news_text = match &self.news {
                Some(client) => match client.search_stock_news(code, &quote_name, 5).await {
                    Ok(items) => format_news_for_prompt(&items),
                    Err(_) => String::new(),
                },
                None => String::new(),
            };

            let indicators = TechnicalIndicators::from_klines(&klines);
            let context = bot_data_context(code, &quote_name, &quote, &indicators, &klines, &news_text);

            // 更新会话状态
            {
                let mut mgr = self.conversations.lock().await;
                let conv = mgr.get_or_create(user_id);
                conv.set_active_stock(code.to_string(), quote_name.clone());
            }

            (quote_name, context)
        } else {
            (cached_name, String::new())
        };

        let llm = match &self.llm {
            Some(c) => c,
            None => {
                self.send_text(req_id,
                    "未配置 LLM（OPENAI_API_KEY），无法进行 AI 分析。请在环境变量中配置后重试。",
                    write,
                ).await;
                return;
            }
        };

        // 构建消息（需要读历史）
        let messages = {
            let mut mgr = self.conversations.lock().await;
            let conv = mgr.get_or_create(user_id);
            let system_prompt = if data_context.is_empty() {
                bot_system_prompt(true)
            } else {
                format!("{}\n\n{}", bot_system_prompt(true), data_context)
            };
            let mut msgs: Vec<Message> = vec![
                Message { role: Role::System, content: system_prompt },
            ];
            let history_start = if conv.history.len() > 10 { conv.history.len() - 10 } else { 0 };
            msgs.extend_from_slice(&conv.history[history_start..]);
            msgs.push(Message { role: Role::User, content: user_text.to_string() });
            msgs
        };

        match llm.chat(messages).await {
            Ok(response) => {
                {
                    let mut mgr = self.conversations.lock().await;
                    let conv = mgr.get_or_create(user_id);
                    conv.add_turn(user_text.to_string(), response.clone());
                }
                self.send_stream_response(req_id, &stream_id, &response, write).await;
            }
            Err(e) => {
                self.send_stream(req_id, &stream_id, true,
                    &format!("AI 回复失败: {}", e), write).await;
            }
        }
    }

    /// 追问模式：无新代码但有活跃标的 → 刷新数据 → LLM 回答
    async fn handle_followup_conversation(
        &self,
        req_id: &str,
        user_id: &str,
        user_text: &str,
        write: &WsSender,
    ) {
        let stream_id = uuid::Uuid::new_v4().to_string();

        let (code, name) = {
            let mut mgr = self.conversations.lock().await;
            let conv = mgr.get_or_create(user_id);
            (
                conv.active_code.clone().unwrap_or_default(),
                conv.active_name.clone().unwrap_or_default(),
            )
        };

        // 进度反馈（WeChat stream 协议要求首条消息 finish=false）
        self.send_stream(req_id, &stream_id, false, "正在获取最新数据...", write).await;

        // 刷新数据
        let data_context = if let Ok(quote) = self.provider.get_quote(&code).await {
            let klines = self.provider.get_klines(&code, 30).await.unwrap_or_default();
            let indicators = TechnicalIndicators::from_klines(&klines);
            let news_text = match &self.news {
                Some(client) => match client.search_stock_news(&code, &name, 5).await {
                    Ok(items) => format_news_for_prompt(&items),
                    Err(_) => String::new(),
                },
                None => String::new(),
            };
            {
                let mut mgr = self.conversations.lock().await;
                let conv = mgr.get_or_create(user_id);
                conv.set_active_stock(code.clone(), name.clone());
            }
            bot_data_context(&code, &name, &quote, &indicators, &klines, &news_text)
        } else {
            String::new()
        };

        let llm = match &self.llm {
            Some(c) => c,
            None => {
                self.send_text(req_id,
                    "未配置 LLM（OPENAI_API_KEY），无法进行 AI 分析。请在环境变量中配置后重试。",
                    write,
                ).await;
                return;
            }
        };

        let messages = {
            let mut mgr = self.conversations.lock().await;
            let conv = mgr.get_or_create(user_id);
            let system_prompt = if data_context.is_empty() {
                bot_system_prompt(true)
            } else {
                format!("{}\n\n{}", bot_system_prompt(true), data_context)
            };
            let mut msgs: Vec<Message> = vec![
                Message { role: Role::System, content: system_prompt },
            ];
            let history_start = if conv.history.len() > 10 { conv.history.len() - 10 } else { 0 };
            msgs.extend_from_slice(&conv.history[history_start..]);
            msgs.push(Message { role: Role::User, content: user_text.to_string() });
            msgs
        };

        match llm.chat(messages).await {
            Ok(response) => {
                {
                    let mut mgr = self.conversations.lock().await;
                    let conv = mgr.get_or_create(user_id);
                    conv.add_turn(user_text.to_string(), response.clone());
                }
                self.send_stream_response(req_id, &stream_id, &response, write).await;
            }
            Err(e) => {
                self.send_stream(req_id, &stream_id, true,
                    &format!("AI 回复失败: {}", e), write).await;
            }
        }
    }

    /// 通用聊天模式：无股票代码无活跃标的
    async fn handle_general_chat(
        &self,
        req_id: &str,
        user_id: &str,
        user_text: &str,
        write: &WsSender,
    ) {
        let stream_id = uuid::Uuid::new_v4().to_string();

        let llm = match &self.llm {
            Some(c) => c,
            None => {
                self.send_text(req_id,
                    "你好！我是 Stock AI 股票分析助手。\n\n请发送股票代码开始分析，例如：\n• 600519（贵州茅台）\n• hk00700（腾讯控股）\n• AAPL（苹果）\n\n也可以问我投资知识问题哦！",
                    write,
                ).await;
                return;
            }
        };

        // 先发送思考进度（WeChat stream 协议要求首条消息 finish=false）
        self.send_stream(req_id, &stream_id, false, "正在思考...", write).await;

        let messages = {
            let mut mgr = self.conversations.lock().await;
            let conv = mgr.get_or_create(user_id);
            let mut msgs: Vec<Message> = vec![
                Message { role: Role::System, content: bot_system_prompt(false) },
            ];
            let history_start = if conv.history.len() > 10 { conv.history.len() - 10 } else { 0 };
            msgs.extend_from_slice(&conv.history[history_start..]);
            msgs.push(Message { role: Role::User, content: user_text.to_string() });
            msgs
        };

        match llm.chat(messages).await {
            Ok(response) => {
                {
                    let mut mgr = self.conversations.lock().await;
                    let conv = mgr.get_or_create(user_id);
                    conv.add_turn(user_text.to_string(), response.clone());
                }
                self.send_stream_response(req_id, &stream_id, &response, write).await;
            }
            Err(e) => {
                self.send_stream(req_id, &stream_id, true,
                    &format!("AI 回复失败: {}", e), write).await;
            }
        }
    }

    /// 分段流式发送长回复（超过1800字时分句拆分）
    async fn send_stream_response(&self, req_id: &str, stream_id: &str, text: &str, write: &WsSender) {
        let max_chunk = 1800usize;
        if text.chars().count() <= max_chunk {
            self.send_stream(req_id, stream_id, true, text, write).await;
            return;
        }

        let chunks = split_text_for_stream(text, max_chunk);
        let last_idx = chunks.len().saturating_sub(1);
        for (i, chunk) in chunks.into_iter().enumerate() {
            let is_last = i == last_idx;
            self.send_stream(req_id, stream_id, is_last, &chunk, write).await;
            if !is_last {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            }
        }
    }

    /// 执行股票分析 + 流式回复（使用共享流水线，进度通过 channel 转发为流式消息）
    async fn run_analysis(&self, req_id: &str, code: &str, write: &WsSender) {
        let stream_id = uuid::Uuid::new_v4().to_string();

        // 创建进度通道，在后台任务中将进度消息转为 WeChat 流式消息
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let forward_write = write.clone();
        let forward_req_id = req_id.to_string();
        let forward_stream_id = stream_id.clone();
        let forward_handle = tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                let body = serde_json::json!({
                    "msgtype": "stream",
                    "stream": {
                        "id": &forward_stream_id,
                        "finish": false,
                        "content": msg
                    }
                });
                let req = WsRequest {
                    cmd: "aibot_respond_msg".into(),
                    headers: WsHeaders { req_id: forward_req_id.clone() },
                    body,
                };
                let Ok(json_str) = serde_json::to_string(&req) else { break };
                if forward_write.lock().await.send(WsMessage::Text(json_str)).await.is_err() {
                    break;
                }
            }
        });

        // 调用共享流水线
        let ctx = analyze_stock(
            code,
            &self.provider,
            self.news.as_deref(),
            self.llm.as_deref(),
            Some(&tx),
        ).await;

        // 关闭进度通道，等待转发任务结束
        drop(tx);
        let _ = forward_handle.await;

        match ctx {
            Some(ctx) => {
                // 保存到数据库
                if let Some(ref storage) = self.storage {
                    if let Err(e) = storage.save_analysis(code, &ctx.result) {
                        tracing::warn!("WxBot: 保存分析结果失败: {}", e);
                    }
                }
                // 使用与 CLI 一致的富文本格式
                let msg = format_rich_report(code, &ctx.result, &ctx.quote, &ctx.klines);
                // 分段流式发送（超长时自动拆分）
                self.send_stream_response(req_id, &stream_id, &msg, write).await;
            }
            None => {
                // 分析失败：错误信息已通过进度通道发送
                // 发送一条 finish=true 的流式消息以结束 stream
                self.send_stream(req_id, &stream_id, true, "", write).await;
            }
        }
    }

    // ─── 发送辅助方法 ───

    async fn send_text(&self, req_id: &str, text: &str, write: &WsSender) {
        let req = WsRequest {
            cmd: "aibot_respond_msg".into(),
            headers: WsHeaders { req_id: req_id.to_string() },
            body: json!({
                "msgtype": "text",
                "text": {"content": text}
            }),
        };
        self.send_raw(&req, write).await;
    }

    async fn send_stream(&self, req_id: &str, stream_id: &str, finish: bool, text: &str, write: &WsSender) {
        let mut body = json!({
            "msgtype": "stream",
            "stream": {
                "id": stream_id,
                "finish": finish,
                "content": text
            }
        });

        if finish {
            body["stream"]["feedback"] = json!({"id": stream_id});
        }

        let req = WsRequest {
            cmd: "aibot_respond_msg".into(),
            headers: WsHeaders { req_id: req_id.to_string() },
            body,
        };
        self.send_raw(&req, write).await;
    }

    async fn send_raw(&self, req: &WsRequest, write: &WsSender) {
        let Ok(json_str) = serde_json::to_string(req) else { return };
        if let Err(e) = write.lock().await.send(WsMessage::Text(json_str)).await {
            tracing::error!("WxBot: 发送消息失败: {}", e);
        }
    }
}

// ─── 工具函数 ───

/// 从文本中提取股票代码
fn extract_stock_code(text: &str) -> Option<String> {
    // A股 6 位数字
    let a_share = regex::Regex::new(r"(?i)\b(60\d{4}|00\d{4}|30\d{4})\b").unwrap();
    if let Some(cap) = a_share.find(text) {
        return Some(cap.as_str().to_string());
    }

    // 港股 hk + 数字
    let hk = regex::Regex::new(r"(?i)\b(hk\d{4,5})\b").unwrap();
    if let Some(cap) = hk.find(text) {
        return Some(cap.as_str().to_uppercase().to_string());
    }

    // 美股 1-5 个大写字母（排除常见中文拼音）
    let us_stopwords = ["A", "I", "AI", "LLM", "API", "CEO", "IT", "OK", "US", "HK"];
    let us = regex::Regex::new(r"\b([A-Z]{2,5})\b").unwrap();
    if let Some(cap) = us.find(&text.to_uppercase()) {
        let code = cap.as_str();
        if !us_stopwords.contains(&code) {
            return Some(code.to_string());
        }
    }

    None
}

/// 按句子边界拆分长文本用于流式发送
fn split_text_for_stream(text: &str, max_chars: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();

    // 先按段落分
    for para in text.split("\n\n") {
        if current.chars().count() + para.chars().count() + 2 <= max_chars {
            if !current.is_empty() {
                current.push_str("\n\n");
            }
            current.push_str(para);
        } else {
            // 当前段落在加入后会超长，先保存当前块
            if !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }

            // 如果单个段落就超长，按句子拆分
            if para.chars().count() <= max_chars {
                current = para.to_string();
            } else {
                let mut sentence = String::new();
                for ch in para.chars() {
                    sentence.push(ch);
                    // 中文句号、问号、感叹号、换行、英文句号后跟空格
                    let is_boundary = matches!(ch, '\n' | '。' | '！' | '？')
                        || (ch == '.' && sentence.ends_with(". "));
                    if is_boundary && sentence.chars().count() >= max_chars / 2 {
                        if current.chars().count() + sentence.chars().count() <= max_chars {
                            current.push_str(&sentence);
                            sentence.clear();
                        } else {
                            if !current.is_empty() {
                                chunks.push(std::mem::take(&mut current));
                            }
                            current = std::mem::take(&mut sentence);
                        }
                    }
                }
                if !sentence.is_empty() {
                    if current.chars().count() + sentence.chars().count() <= max_chars {
                        current.push_str(&sentence);
                    } else {
                        if !current.is_empty() {
                            chunks.push(std::mem::take(&mut current));
                        }
                        current = sentence;
                    }
                }
            }
        }
    }

    if !current.is_empty() {
        chunks.push(current);
    }

    if chunks.is_empty() {
        vec![text.to_string()]
    } else {
        chunks
    }
}

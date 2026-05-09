//! 多轮对话状态管理
//!
//! 每个企业微信用户在内存中维护一份会话状态，
//! 包含历史消息、当前讨论的股票标的和数据缓存时效。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::llm::Message;

/// 单个用户的对话上下文
#[derive(Debug, Clone)]
pub struct Conversation {
    /// 最近 N 轮对话历史（user + assistant 交替）
    pub history: Vec<Message>,
    /// 当前正在讨论的股票代码
    pub active_code: Option<String>,
    /// 当前正在讨论的股票名称
    pub active_name: Option<String>,
    /// 上次获取股票数据的时间（用于判断缓存是否过期）
    pub last_data_fetch: Option<Instant>,
    /// 上次活动时间（用于 TTL 淘汰）
    pub last_activity: Instant,
}

impl Conversation {
    pub fn new() -> Self {
        Self {
            history: Vec::new(),
            active_code: None,
            active_name: None,
            last_data_fetch: None,
            last_activity: Instant::now(),
        }
    }

    /// 记录一轮对话
    pub fn add_turn(&mut self, user_msg: String, assistant_msg: String) {
        self.history.push(Message {
            role: crate::llm::Role::User,
            content: user_msg,
        });
        self.history.push(Message {
            role: crate::llm::Role::Assistant,
            content: assistant_msg,
        });
        // 保留最近10轮（20条消息）
        let max_msgs = 20;
        if self.history.len() > max_msgs {
            let drain_count = self.history.len() - max_msgs;
            self.history.drain(0..drain_count);
        }
        self.last_activity = Instant::now();
    }

    /// 更新当前讨论的股票标的
    pub fn set_active_stock(&mut self, code: String, name: String) {
        self.active_code = Some(code);
        self.active_name = Some(name);
        self.last_data_fetch = Some(Instant::now());
    }

    /// 股票数据是否仍在有效期内（默认5分钟）
    pub fn is_data_fresh(&self, ttl: Duration) -> bool {
        self.last_data_fetch
            .map(|t| t.elapsed() < ttl)
            .unwrap_or(false)
    }
}

/// 会话管理器
///
/// 按 user_id 维护所有活跃会话，提供 TTL 淘汰。
pub struct ConversationManager {
    conversations: HashMap<String, Conversation>,
    /// 数据缓存有效期
    data_ttl: Duration,
    /// 不活跃会话过期时间
    session_ttl: Duration,
}

impl ConversationManager {
    pub fn new() -> Self {
        Self {
            conversations: HashMap::new(),
            data_ttl: Duration::from_secs(300),
            session_ttl: Duration::from_secs(1800),
        }
    }

    /// 获取或创建用户会话（自动清理过期会话）
    pub fn get_or_create(&mut self, user_id: &str) -> &mut Conversation {
        let expired = self
            .conversations
            .get(user_id)
            .map(|c| c.last_activity.elapsed() >= self.session_ttl)
            .unwrap_or(false);
        if expired {
            self.conversations.remove(user_id);
        }

        self.conversations
            .entry(user_id.to_string())
            .or_insert_with(Conversation::new)
    }

    /// 数据缓存 TTL
    pub fn data_ttl(&self) -> Duration {
        self.data_ttl
    }
}

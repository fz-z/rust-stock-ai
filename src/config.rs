use std::env;
use std::fs;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("环境变量读取失败: {0}")]
    EnvError(#[from] env::VarError),
    #[error("文件读取失败: {0}")]
    FileError(#[from] std::io::Error),
    #[error("配置无效: {0}")]
    InvalidConfig(String),
}

#[derive(Debug, Clone)]
pub struct Config {
    /// 股票列表，逗号分隔
    pub stocks: Vec<String>,
    /// LLM API Key
    pub llm_api_key: Option<String>,
    /// LLM Base URL (OpenAI兼容)
    pub llm_base_url: Option<String>,
    /// LLM Model 名称
    pub llm_model: Option<String>,
    /// 通知 Webhook URL
    pub notify_webhook: Option<String>,
    /// 调试模式
    pub debug: bool,
    /// dry run 模式
    pub dry_run: bool,
    /// 跳过通知
    pub no_notify: bool,
    /// 并发数
    pub max_workers: usize,
    /// 企业微信智能机器人 BotID
    pub wx_bot_id: Option<String>,
    /// 企业微信智能机器人 Secret
    pub wx_bot_secret: Option<String>,
}

impl Config {
    /// 从环境变量加载配置
    pub fn from_env() -> Result<Self, ConfigError> {
        // 加载 .env 文件（如果存在）
        load_dotenv();

        let stocks = env::var("STOCK_LIST")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let llm_api_key = env::var("OPENAI_API_KEY").ok();
        let llm_base_url = env::var("OPENAI_BASE_URL").ok();
        let llm_model = env::var("OPENAI_MODEL").ok();

        // 通知 Webhook: 尝试多个渠道
        let notify_webhook = env::var("WECHAT_WEBHOOK_URL")
            .ok()
            .or_else(|| env::var("FEISHU_WEBHOOK_URL").ok())
            .or_else(|| env::var("CUSTOM_WEBHOOK_URLS").ok());

        let debug = env::var("DEBUG")
            .map(|v| v.to_lowercase() == "true")
            .unwrap_or(false);

        let dry_run = env::var("DRY_RUN")
            .map(|v| v.to_lowercase() == "true")
            .unwrap_or(false);

        let no_notify = env::var("NO_NOTIFY")
            .map(|v| v.to_lowercase() == "true")
            .unwrap_or(false);

        let max_workers = env::var("MAX_WORKERS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3);

        let wx_bot_id = env::var("WX_BOT_ID").ok();
        let wx_bot_secret = env::var("WX_BOT_SECRET").ok();

        Ok(Config {
            stocks,
            llm_api_key,
            llm_base_url,
            llm_model,
            notify_webhook,
            debug,
            dry_run,
            no_notify,
            max_workers,
            wx_bot_id,
            wx_bot_secret,
        })
    }

    /// 验证配置是否有效
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.stocks.is_empty() {
            return Err(ConfigError::InvalidConfig(
                "股票列表为空，请配置 STOCK_LIST 环境变量".to_string(),
            ));
        }

        // 如果不是 dry_run，需要有 LLM API Key
        if !self.dry_run && self.llm_api_key.is_none() {
            tracing::warn!("未配置 OPENAI_API_KEY，将使用 dry_run 模式");
        }

        Ok(())
    }
}

/// 加载 .env 文件（搜索多个位置）
fn load_dotenv() {
    let mut search_paths: Vec<std::path::PathBuf> = Vec::new();

    // 1. 当前工作目录
    if let Ok(cwd) = env::current_dir() {
        search_paths.push(cwd);
    }

    // 2. 二进制所在目录
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            search_paths.push(parent.to_path_buf());
        }
    }

    // 3. ~/.config/stock-ai/
    if let Some(home) = dirs::home_dir() {
        search_paths.push(home.join(".config/stock-ai"));
    }

    // 4. ~/Library/Application Support/stock-ai/ (macOS)
    if let Some(data) = dirs::config_dir() {
        search_paths.push(data.join("stock-ai"));
    }

    // 5. 用户主目录
    if let Some(home) = dirs::home_dir() {
        search_paths.push(home);
    }

    for dir in &search_paths {
        let env_path = dir.join(".env");
        if env_path.exists() {
            if let Ok(contents) = fs::read_to_string(&env_path) {
                for line in contents.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    if let Some((key, value)) = line.split_once('=') {
                        let key = key.trim();
                        let value = value.trim();
                        if env::var(key).is_err() {
                            env::set_var(key, value);
                        }
                    }
                }
                tracing::info!("已加载 .env 文件: {:?}", env_path);
                return;
            }
        }
    }
}

/// 从 CLI 参数覆盖配置
pub fn override_from_args(
    config: &mut Config,
    stocks: Option<String>,
    debug: bool,
    dry_run: bool,
    no_notify: bool,
    max_workers: Option<usize>,
) {
    if let Some(s) = stocks {
        config.stocks = s
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }

    if debug {
        config.debug = true;
    }

    if dry_run {
        config.dry_run = true;
    }

    if no_notify {
        config.no_notify = true;
    }

    if let Some(workers) = max_workers {
        config.max_workers = workers;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn test_config_from_env() {
        let _lock = ENV_LOCK.lock().unwrap();
        // 保存并清理
        let old_stocks = env::var("STOCK_LIST").ok();
        let old_key = env::var("OPENAI_API_KEY").ok();
        let old_debug = env::var("DEBUG").ok();

        env::set_var("STOCK_LIST", "600519,000001,sh600519");
        env::set_var("OPENAI_API_KEY", "test-key");
        env::set_var("DEBUG", "true");

        let config = Config::from_env().unwrap();

        assert_eq!(config.stocks.len(), 3);
        assert!(config.stocks.contains(&"600519".to_string()));
        assert!(config.debug);
        assert_eq!(config.llm_api_key, Some("test-key".to_string()));

        // 恢复
        restore_env("STOCK_LIST", old_stocks);
        restore_env("OPENAI_API_KEY", old_key);
        restore_env("DEBUG", old_debug);
    }

    #[test]
    fn test_config_validate_empty() {
        let _lock = ENV_LOCK.lock().unwrap();
        let old_stocks = env::var("STOCK_LIST").ok();

        // 设空字符串，不会被 dotenv 覆盖，但 split 后为空
        env::set_var("STOCK_LIST", "");

        let config = Config::from_env().unwrap();
        assert!(config.stocks.is_empty());
        assert!(config.validate().is_err());

        restore_env("STOCK_LIST", old_stocks);
    }

    fn restore_env(key: &str, old: Option<String>) {
        match old {
            Some(v) => env::set_var(key, v),
            None => env::remove_var(key),
        }
    }
}
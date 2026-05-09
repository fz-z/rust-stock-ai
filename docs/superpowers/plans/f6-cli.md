# F6 CLI 命令行 实现计划

> **Goal:** 基于 Clap 4.5 构建多子命令 CLI。支持分析/历史/Web服务/智能机器人，并发控制。

**Architecture:** `Config` 从多路径 .env 加载，CLI 参数可覆盖。`#[derive(Parser)]` + `#[derive(Subcommand)]` 定义所有命令。

---

## Task 1: 配置系统

**File:** `src/config.rs`（新建）

- [ ] **Step 1: 添加依赖**

```bash
cargo add clap --features derive
cargo add dotenv
cargo add dirs
```

- [ ] **Step 2: 创建 src/config.rs**

```rust
use std::env;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("环境变量读取失败: {0}")] EnvError(#[from] env::VarError),
    #[error("文件读取失败: {0}")] FileError(#[from] std::io::Error),
    #[error("配置无效: {0}")] InvalidConfig(String),
}

#[derive(Debug, Clone)]
pub struct Config {
    pub stocks: Vec<String>,
    pub llm_api_key: Option<String>,
    pub llm_base_url: Option<String>,
    pub llm_model: Option<String>,
    pub debug: bool,
    pub dry_run: bool,
    pub no_notify: bool,
    pub max_workers: usize,
    pub wx_bot_id: Option<String>,
    pub wx_bot_secret: Option<String>,
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        load_dotenv();
        let stocks = env::var("STOCK_LIST").unwrap_or_default().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        Ok(Config {
            stocks,
            llm_api_key: env::var("OPENAI_API_KEY").ok(),
            llm_base_url: env::var("OPENAI_BASE_URL").ok(),
            llm_model: env::var("OPENAI_MODEL").ok(),
            debug: env::var("DEBUG").map(|v| v == "true").unwrap_or(false),
            dry_run: false,
            no_notify: env::var("NO_NOTIFY").map(|v| v == "true").unwrap_or(false),
            max_workers: env::var("MAX_WORKERS").ok().and_then(|v| v.parse().ok()).unwrap_or(3),
            wx_bot_id: env::var("WX_BOT_ID").ok(),
            wx_bot_secret: env::var("WX_BOT_SECRET").ok(),
        })
    }
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.stocks.is_empty() { return Err(ConfigError::InvalidConfig("STOCK_LIST 为空".into())); }
        Ok(())
    }
}

fn load_dotenv() {
    let mut paths: Vec<std::path::PathBuf> = vec![];
    if let Ok(cwd) = env::current_dir() { paths.push(cwd); }
    if let Ok(exe) = env::current_exe() { if let Some(p) = exe.parent() { paths.push(p.to_path_buf()); } }
    if let Some(home) = dirs::home_dir() { paths.push(home.join(".config/stock-ai")); paths.push(home); }
    for dir in &paths {
        let env_path = dir.join(".env");
        if env_path.exists() {
            if let Ok(contents) = std::fs::read_to_string(&env_path) {
                for line in contents.lines().map(|l| l.trim()).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                    if let Some((k, v)) = line.split_once('=') {
                        if env::var(k.trim()).is_err() { env::set_var(k.trim(), v.trim()); }
                    }
                }
            }
            tracing::info!("已加载 .env: {:?}", env_path);
            return;
        }
    }
}

pub fn override_from_args(config: &mut Config, stocks: Option<String>, debug: bool, dry_run: bool, no_notify: bool, workers: Option<usize>) {
    if let Some(s) = stocks { config.stocks = s.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(); }
    if debug { config.debug = true; }
    if dry_run { config.dry_run = true; }
    if no_notify { config.no_notify = true; }
    if let Some(w) = workers { config.max_workers = w; }
}
```

- [ ] **Step 3: lib.rs 声明**

```rust
pub mod config;
pub use config::Config;
```

- [ ] **Step 4: 编译 + 测试**

```bash
cargo test config
```

- [ ] **Step 5: Commit**

```bash
git add -A && git commit -m "feat: add multi-path .env config system"
```

---

## Task 2: CLI 主入口

**File:** `src/main.rs`（新建）

- [ ] **Step 1: 创建 main.rs — CLI 结构 + 子命令**

```rust
use clap::{Parser, Subcommand};
use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(Parser)] #[command(name = "stock", about = "股票智能分析工具")]
struct Cli {
    #[arg(short = 's', long)] stocks: Option<String>,
    #[arg(long)] debug: bool,
    #[arg(long)] dry_run: bool,
    #[arg(long)] no_notify: bool,
    #[arg(long)] workers: Option<usize>,
    #[command(subcommand)] command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    Serve { #[arg(long, default_value_t = 8080)] port: u16 },
    History { code: Option<String>, #[arg(long, default_value_t = 50)] limit: u32 },
    Bot,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();
    let mut config = stock_ai::Config::from_env()?;
    let cli = Cli::parse();
    stock_ai::config::override_from_args(&mut config, cli.stocks, cli.debug, cli.dry_run, cli.no_notify, cli.workers);

    let provider = Arc::new(stock_ai::MultiProvider::with_default_chain());
    let storage = Arc::new(stock_ai::Storage::new(None)?);
    let llm = stock_ai::LlmConfig::from_env().map(|c| Arc::new(stock_ai::LlmClient::new(c)));
    let news = std::env::var("ANSPIRE_API_KEY").ok().map(|_| Arc::new(stock_ai::NewsClient::new(reqwest::Client::new())));

    match cli.command {
        Some(Commands::Serve { port }) => {
            // Task F8 中实现
            println!("Web 服务启动在 http://localhost:{}", port);
        }
        Some(Commands::History { code, limit }) => {
            let records = storage.get_history(code.as_deref(), limit)?;
            for r in records {
                println!("[{}] {} {} | {} | {} | {}", r.created_at, r.code, r.name, r.action, r.risk_level, r.summary);
            }
        }
        Some(Commands::Bot) => {
            // Task F10 中实现
            println!("Bot 启动需要在 F10 中实现");
        }
        None => {
            if config.stocks.is_empty() {
                // 大盘复盘
                let tf = stock_ai::data::tickflow::TickFlowProvider::new(reqwest::Client::new());
                if let Ok(indices) = tf.get_major_indices().await {
                    let lines: Vec<(String, String)> = indices.iter().map(|i| (i.name.clone(), format!("{} {:+.2}%", i.price, i.change_percent))).collect();
                    println!("{}", stock_ai::format_market_review(&lines));
                }
            } else {
                // 批量分析（并发控制）
                run_analysis(&config, &provider, &storage, &llm, &news).await?;
            }
        }
    }
    Ok(())
}

async fn run_analysis(
    config: &stock_ai::Config, provider: &stock_ai::MultiProvider,
    storage: &stock_ai::Storage, llm: &Option<Arc<stock_ai::LlmClient>>, news: &Option<Arc<stock_ai::NewsClient>>,
) -> anyhow::Result<()> {
    let semaphore = Arc::new(Semaphore::new(config.max_workers));
    let mut handles = vec![];
    for code in &config.stocks {
        let code = code.clone();
        let permit = semaphore.clone().acquire_owned().await?;
        let (provider, llm, news, storage) = (provider.clone(), llm.clone(), news.clone(), storage.clone());
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            match stock_ai::analyze_stock(&code, &provider, news.as_deref(), llm.as_deref()).await {
                Some(ctx) => {
                    let report = stock_ai::format_rich_report(&code, &ctx.result, &ctx.quote, &ctx.klines);
                    println!("{}", report);
                    let _ = storage.save_analysis(&code, &ctx.result);
                    if !config.no_notify {
                        if let Some(cfg) = stock_ai::NotifyConfig::from_env() {
                            let _ = stock_ai::NotifyClient::new(cfg).send_markdown(&format!("{} 分析", &code), &report).await;
                        }
                    }
                }
                None => tracing::error!("分析失败: {}", code),
            }
        }));
    }
    for h in handles { let _ = h.await; }
    Ok(())
}
```

- [ ] **Step 2: 编译验证**

```bash
cargo check
```

Expected: 编译通过。

- [ ] **Step 3: 测试 dry-run**

```bash
cargo run -- -s 600519 --dry-run
```

Expected: 控制台输出分析结果。

- [ ] **Step 4: Commit**

```bash
git add -A && git commit -m "feat: add Clap CLI with history/market-review/concurrent-analysis"
```

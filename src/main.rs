use clap::{Parser, Subcommand};
use std::process;
use std::sync::Arc;
use tokio::sync::Semaphore;

use stock_ai::config::{override_from_args, Config};
use stock_ai::notify::{format_rich_report, NotifyClient, NotifyConfig};
use stock_ai::pipeline::analyze_stock;
use stock_ai::storage::Storage;
use stock_ai::{AnalysisResult, KLine, LlmClient, LlmConfig, MultiProvider, MultiSectorProvider, NewsClient, Quote};

#[derive(Parser, Debug)]
#[command(name = "stock-ai")]
#[command(about = "轻量级股票智能分析工具", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// 股票代码，逗号分隔（覆盖环境变量）
    #[arg(long, short)]
    stocks: Option<String>,

    /// 启用调试模式
    #[arg(long, default_value = "false")]
    debug: bool,

    /// 仅获取数据，不进行 AI 分析
    #[arg(long, default_value = "false")]
    dry_run: bool,

    /// 不发送推送通知
    #[arg(long, default_value = "false")]
    no_notify: bool,

    /// 并发线程数
    #[arg(long)]
    workers: Option<usize>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// 查看历史分析记录
    History {
        /// 股票代码过滤
        #[arg(long, short)]
        code: Option<String>,

        /// 显示条数，默认 20
        #[arg(long, default_value = "20")]
        limit: u32,
    },
    /// 启动 Web 服务
    Serve {
        /// 监听端口，默认 8080
        #[arg(long, default_value = "8080")]
        port: u16,
    },
    /// 启动企业微信智能机器人（双向交互）
    Bot,
    /// 查看大盘指数
    Market,
    /// 从指定行业板块推荐优质股
    Recommend {
        /// 板块名称或代码（如 白酒、BK0477）
        #[arg(long, short)]
        sector: String,

        /// 推荐数量，默认 3
        #[arg(long, short = 'n', default_value = "3")]
        count: usize,
    },
}

/// 单只股票的分析流程（共享流水线，返回行情+K线用于丰富推送）
async fn analyze_single(
    code: &str,
    provider: &MultiProvider,
    news: Option<&NewsClient>,
    llm: Option<&LlmClient>,
    dry_run: bool,
) -> Option<(String, AnalysisResult, Quote, Vec<KLine>)> {
    if dry_run {
        tracing::info!("[Dry Run] 跳过 LLM 调用");
        return None;
    }

    tracing::info!("\n===== 分析 {} =====", code);

    let ctx = analyze_stock(code, provider, news, llm, None).await?;
    Some((code.to_string(), ctx.result, ctx.quote, ctx.klines))
}

#[tokio::main]
async fn main() {
    // 初始化日志
    let log_level = if std::env::var("DEBUG")
        .map(|v| v == "true")
        .unwrap_or(false)
    {
        tracing::Level::DEBUG
    } else {
        tracing::Level::INFO
    };
    tracing_subscriber::fmt().with_max_level(log_level).init();

    // 解析 CLI 参数
    let cli = Cli::parse();

    // 处理子命令
    if let Some(cmd) = &cli.command {
        match cmd {
            Command::History { code, limit } => {
                match Storage::new(None) {
                    Ok(storage) => {
                        let records = storage.get_history(code.as_deref(), *limit)
                            .unwrap_or_default();
                        if records.is_empty() {
                            println!("暂无分析记录");
                        } else {
                            println!("\n{:<6} {:<10} {:<8} {:<30} {:<8} {:<16}",
                                "ID", "代码", "操作", "结论", "风险", "时间");
                            println!("{}", "-".repeat(80));
                            for r in &records {
                                let summary_short: String = r.summary.chars().take(26).collect();
                                let time_short: String = r.created_at.chars().take(16).collect();
                                println!("{:<6} {:<10} {:<8} {:<30} {:<8} {:<16}",
                                    r.id,
                                    r.code,
                                    r.action,
                                    summary_short,
                                    r.risk_level,
                                    time_short,
                                );
                            }
                            println!("\n共 {} 条记录", records.len());
                            println!("数据库: {}/data.db",
                                std::env::current_dir().unwrap_or_default().display());
                        }
                    }
                    Err(e) => eprintln!("数据库打开失败: {}", e),
                }
                return;
            }
            Command::Serve { port } => {
                // 确保 .env 已加载
                let _ = Config::from_env();
                let storage = Storage::new(None)
                    .map(Arc::new)
                    .unwrap_or_else(|e| {
                        tracing::error!("数据库初始化失败: {}", e);
                        process::exit(1);
                    });
                let provider = Arc::new(MultiProvider::new());
                let llm = LlmConfig::from_env().map(|cfg| {
                    tracing::info!("LLM: {} @ {}", cfg.model, cfg.base_url);
                    Arc::new(LlmClient::new(cfg))
                });
                let http_client = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(15))
                    .build()
                    .expect("Failed to create HTTP client");
                let sector = Arc::new(MultiSectorProvider::new(http_client.clone()));
                let news = std::env::var("ANSPIRE_API_KEY").ok().map(|_| {
                    Arc::new(NewsClient::new(http_client.clone()))
                });
                let tickflow = std::env::var("TICKFLOW_API_KEY").ok().map(|_| {
                    Arc::new(stock_ai::data::tickflow::TickFlowProvider::new(http_client))
                });

                let state = stock_ai::web::AppState { storage, provider, llm, news, tickflow, sector };
                let app = stock_ai::web::router(state);
                let addr = format!("0.0.0.0:{}", port);
                tracing::info!("Web 服务启动: http://localhost:{}", port);
                let listener = tokio::net::TcpListener::bind(&addr).await.unwrap_or_else(|e| {
                    tracing::error!("绑定端口失败: {}", e);
                    process::exit(1);
                });
                axum::serve(listener, app).await.unwrap_or_else(|e| {
                    tracing::error!("服务启动失败: {}", e);
                    process::exit(1);
                });
                return;
            }
            Command::Bot => {
                let config = match Config::from_env() {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::error!("配置加载失败: {}", e);
                        process::exit(1);
                    }
                };

                let (bot_id, bot_secret) = match (config.wx_bot_id.as_ref(), config.wx_bot_secret.as_ref()) {
                    (Some(id), Some(secret)) => (id.clone(), secret.clone()),
                    _ => {
                        tracing::error!("请配置 WX_BOT_ID 和 WX_BOT_SECRET 环境变量");
                        process::exit(1);
                    }
                };

                let provider = Arc::new(MultiProvider::new());
                let llm = LlmConfig::from_env().map(|cfg| {
                    tracing::info!("LLM: {} @ {}", cfg.model, cfg.base_url);
                    Arc::new(LlmClient::new(cfg))
                });
                let http_client = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(15))
                    .build()
                    .expect("Failed to create HTTP client");
                let news = std::env::var("ANSPIRE_API_KEY").ok().map(|_| {
                    Arc::new(NewsClient::new(http_client))
                });
                let storage = Storage::new(None)
                    .map(Arc::new)
                    .map_err(|e| tracing::warn!("数据库初始化失败: {}", e))
                    .ok();

                tracing::info!("启动企业微信智能机器人...");
                let bot = stock_ai::wxbot::WxBot::new(bot_id, bot_secret, provider, llm, news, storage);
                bot.run().await;
                return;
            }
            Command::Market => {
                let http_client = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(15))
                    .build()
                    .expect("Failed to create HTTP client");
                let tf = stock_ai::data::tickflow::TickFlowProvider::new(http_client);

                match tf.get_major_indices().await {
                    Ok(indices) if !indices.is_empty() => {
                        let msg = stock_ai::data::tickflow::format_market_review(&indices);
                        println!("{}", msg);

                        // 推送通知
                        if let Some(cfg) = stock_ai::notify::NotifyConfig::from_env() {
                            let notifier = stock_ai::notify::NotifyClient::new(cfg);
                            if let Err(e) = notifier.send_markdown("大盘指数", &msg).await {
                                tracing::error!("大盘推送失败: {}", e);
                            }
                        }
                    }
                    Ok(_) => println!("暂无大盘数据"),
                    Err(e) => tracing::error!("大盘指数获取失败: {}", e),
                }
                return;
            }
            Command::Recommend { sector, count } => {
                let config = match Config::from_env() {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::error!("配置加载失败: {}", e);
                        process::exit(1);
                    }
                };

                let provider = Arc::new(MultiProvider::new());
                let http_client = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(30))
                    .build()
                    .expect("Failed to create HTTP client");
                let sector_provider = MultiSectorProvider::new(http_client.clone());

                let llm = LlmConfig::from_env().map(|cfg| {
                    tracing::info!("LLM: {} @ {}", cfg.model, cfg.base_url);
                    LlmClient::new(cfg)
                });

                let news = std::env::var("ANSPIRE_API_KEY").ok().map(|_| {
                    NewsClient::new(http_client)
                });

                tracing::info!("板块推荐: {} (数量: {})", sector, count);

                match stock_ai::run_recommend(
                    sector,
                    *count,
                    Arc::clone(&provider),
                    &sector_provider,
                    news.as_ref(),
                    llm.as_ref(),
                ).await {
                    Ok(result) => {
                        println!("\n📊 板块: {}（共 {} 只成分股）\n", result.sector, result.total);
                        for (i, r) in result.recommendations.iter().enumerate() {
                            println!("{}. {} ({})  得分: {}/100  ${:.2}  {:+.2}%",
                                i + 1, r.name, r.code, r.score, r.price, r.change_pct);
                            println!("   理由: {}", r.reason);
                            println!("   操作: {}  风险: {}", r.action, r.risk_level);
                            if let Some(bp) = r.buy_price {
                                println!("   买入: {:.2}  止损: {:.2}  目标: {:.2}",
                                    bp,
                                    r.stop_loss.unwrap_or(0.0),
                                    r.target_price.unwrap_or(0.0));
                            }
                            println!();
                        }

                        // 推送通知
                        if !config.no_notify {
                            if let Some(cfg) = stock_ai::notify::NotifyConfig::from_env() {
                                let notifier = stock_ai::notify::NotifyClient::new(cfg);
                                let mut msg = format!("📊 板块推荐: {}\n\n", result.sector);
                                for (i, r) in result.recommendations.iter().enumerate() {
                                    msg.push_str(&format!(
                                        "{}. {} ({})  {}/100分  {:.2}\n理由: {}\n操作: {} 风险: {}\n\n",
                                        i + 1, r.name, r.code, r.score,
                                        r.price, r.reason, r.action, r.risk_level
                                    ));
                                }
                                let _ = notifier.send_markdown("板块推荐", &msg).await;
                            }
                        }
                    }
                    Err(e) => {
                        tracing::error!("推荐失败: {}", e);
                        eprintln!("推荐失败: {}", e);
                        process::exit(1);
                    }
                }
                return;
            }
        }
    }

    // 加载配置
    let mut config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("配置加载失败: {}", e);
            process::exit(1);
        }
    };

    // CLI 参数覆盖配置
    override_from_args(
        &mut config,
        cli.stocks,
        cli.debug,
        cli.dry_run,
        cli.no_notify,
        cli.workers,
    );
    if cli.no_notify {
        config.no_notify = true;
    }

    if let Err(e) = config.validate() {
        tracing::error!("配置验证失败: {}", e);
        process::exit(1);
    }

    tracing::info!("股票列表: {:?}", config.stocks);

    // 初始化数据提供者
    let provider = Arc::new(MultiProvider::new());

    // 初始化 LLM 客户端
    let llm = LlmConfig::from_env().map(|cfg| {
        tracing::info!("LLM: {} @ {}", cfg.model, cfg.base_url);
        Arc::new(LlmClient::new(cfg))
    });

    // 初始化新闻搜索
    let http_client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .expect("Failed to create HTTP client");
    let news = std::env::var("ANSPIRE_API_KEY").ok().map(|_| {
        tracing::info!("Anspire: 新闻搜索已启用");
        Arc::new(NewsClient::new(http_client.clone()))
    });

    // 初始化存储
    let storage = Storage::new(None)
        .map(Arc::new)
        .map_err(|e| tracing::warn!("数据库初始化失败: {}", e))
        .ok();

    // 并发分析（通过信号量控制并发数）
    let semaphore = Arc::new(Semaphore::new(config.max_workers));
    let mut handles = Vec::new();

    for code in &config.stocks {
        let code = code.clone();
        let provider = Arc::clone(&provider);
        let llm = llm.clone();
        let news = news.clone();
        let semaphore = Arc::clone(&semaphore);
        let dry_run = config.dry_run;

        handles.push(tokio::spawn(async move {
            let _permit = semaphore.acquire().await;
            analyze_single(&code, &provider, news.as_deref(), llm.as_deref(), dry_run).await
        }));
    }

    // 收集结果
    let mut results: Vec<(String, AnalysisResult, Quote, Vec<KLine>)> = Vec::new();
    for handle in handles {
        match handle.await {
            Ok(Some((code, result, quote, klines))) => {
                // 保存到数据库
                if let Some(ref s) = storage {
                    if let Err(e) = s.save_analysis(&code, &result) {
                        tracing::warn!("保存分析结果失败: {}", e);
                    }
                }
                results.push((code, result, quote, klines));
            }
            Ok(None) => {}
            Err(e) => tracing::error!("任务执行失败: {}", e),
        }
    }

    // 发送通知
    if results.is_empty() {
        tracing::info!("无分析结果");
    } else {
        let notify = if config.no_notify {
            None
        } else {
            match NotifyConfig::from_env() {
                Some(cfg) => {
                    tracing::info!("通知渠道: {:?}", cfg.channel);
                    Some(NotifyClient::new(cfg))
                }
                None => {
                    tracing::warn!("未配置通知渠道");
                    None
                }
            }
        };

        if let Some(notifier) = notify {
            let mut msg = String::from("股票分析报告\n");

            for (code, result, quote, klines) in &results {
                msg.push_str("━━━━━━━━━━━━━━━━━━\n");
                msg.push_str(&format_rich_report(code, result, quote, klines));
                msg.push('\n');
            }

            let title = if results.len() == 1 {
                format!("{} 分析", results[0].0)
            } else {
                "股票分析报告".to_string()
            };
            match notifier.send_markdown(&title, &msg).await {
                Ok(_) => tracing::info!("通知已发送"),
                Err(e) => tracing::error!("通知发送失败: {}", e),
            }
        }
    }

    tracing::info!("\n===== 分析完成 =====");
}

# CLAUDE.md

## 项目概述

Stock AI 是一个基于 Rust 的轻量级股票智能分析工具。流程：行情获取 → 技术指标计算 → 新闻舆情 → LLM 分析 → 结果推送/存储。

## 铁律

- **严禁主动推送远程仓库**：只有在用户明确说"推送"、"push"、"推到远程"时才能执行 `git push`。提交（commit）可以主动做，但推送必须用户授权。

## 技术栈

- Rust 2021 edition, Tokio 异步运行时
- Axum 0.8 Web 框架, Reqwest HTTP 客户端
- SQLite (rusqlite bundled), Clap 4.5 CLI
- 前端: 原生 HTML/CSS/JS (单页面, ServeDir 静态托管)

## 项目结构

```
src/
├── main.rs          # CLI 入口 (stock / stock serve / stock bot / stock history / stock recommend / stock market)
├── lib.rs           # 模块导出
├── config.rs        # 多路径 .env 加载 + CLI 覆盖
├── data.rs          # DataProvider trait + MultiProvider fallback 调度
├── data/            # 6 个数据源: TickFlow > 东方财富 > Tushare > 雪球 > YFinance + sector (板块)
├── indicator.rs     # MA/MACD/KDJ/RSI/布林带/量比
├── llm.rs           # OpenAI 兼容 LLM 客户端 + Markdown/JSON 双解析
├── llm/prompt.rs    # 分析 Prompt 模板
├── news.rs          # Anspire 新闻搜索
├── notify.rs        # 企微/飞书/钉钉/自定义 Webhook
├── pipeline.rs      # 共享分析流水线 (CLI/Web/Bot 共用)
├── recommend.rs     # 板块推荐引擎 (技术面打分 + LLM 横向对比)
├── strategy.rs      # 五线开花均线策略 (MA10/30/60/90/120)
├── storage.rs       # SQLite (Mutex<Connection>)
├── web.rs           # REST API (/api/health|history|analyze|ask|recommend)
└── wxbot.rs         # 企业微信智能机器人 WebSocket 长连接
```

## 环境变量

| 变量 | 说明 |
|------|------|
| `STOCK_LIST` | 关注股票代码 |
| `OPENAI_API_KEY` / `OPENAI_BASE_URL` / `OPENAI_MODEL` | LLM 配置 |
| `TICKFLOW_API_KEY` | A 股行情 + 大盘指数 |
| `TUSHARE_TOKEN` | A 股 K 线增强 |
| `ANSPIRE_API_KEY` | 新闻舆情 |
| `WECHAT_WEBHOOK_URL` / `FEISHU_WEBHOOK_URL` / `CUSTOM_WEBHOOK_URLS` | 通知渠道（群机器人 webhook） |
| `CUSTOM_WEBHOOK_BEARER_TOKEN` | 自定义 Webhook Bearer Token |
| `WX_BOT_ID` / `WX_BOT_SECRET` | 企业微信智能机器人长连接凭证 |
| `NO_NOTIFY` | 设为 true 跳过通知推送 |

## 关键命令

```bash
cargo build --release
cargo test
cargo clippy
stock -s 600519                 # 分析单只
stock -s 600519,000001          # 分析多只
stock history                   # 历史记录
stock market                    # 大盘指数
stock recommend --sector 白酒    # 板块推荐
stock serve --port 8080         # Web 服务
stock bot                       # 启动企业微信智能机器人（双向交互）
```

## 架构要点

- 数据源按序 fallback, 单个失败不影响整体
- 批量分析用 `Arc<Semaphore>` 控制并发 (默认 3)
- LLM 结果先尝试 JSON 解析, 失败回退 Markdown 正则提取
- Web 和 CLI 共享同一套分析逻辑
- Web 页面分析完成后也会自动推送通知（与 CLI 行为一致）
- 企业微信推送统一使用 text 格式（微信插件不支持 markdown）
- 智能机器人通过 WebSocket 长连接接入，无需公网服务器
- 板块推荐使用技术面打分（5 维度 100 分）初筛 + LLM 横向对比精选，东方财富板块 API 优先
- 五线开花策略检测均线粘合 → 倚天剑突破 → 回踩确认三段式买点信号

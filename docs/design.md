# 技术方案文档

## 1. 技术栈

| 层次 | 技术 | 说明 |
|------|------|------|
| 语言 | Rust (edition 2021) | 异步运行时、零成本抽象 |
| 异步框架 | Tokio | 多线程异步运行时，支撑并发数据拉取 |
| HTTP 客户端 | Reqwest | 异步 HTTP，连接各数据源和 LLM API |
| Web 框架 | Axum 0.8 | Tokio 原生，高性能路由 + 中间件 |
| 数据库 | SQLite (rusqlite bundled) | 嵌入式，零配置，单文件存储 |
| CLI | Clap 4.5 (derive) | 声明式参数解析 + 子命令 |
| 序列化 | Serde + serde_json | JSON 与 API 交互 |
| 日志 | Tracing + tracing-subscriber | 结构化日志，支持 env-filter 按模块过滤 |
| 错误处理 | Thiserror | 自定义错误类型，Display + Error 派生 |
| 时间 | Chrono | 日期格式化和时间计算 |
| 正则 | Regex | 解析 LLM 输出中的价格数字 |
| WebSocket | tokio-tungstenite 0.24 + native-tls | 企业微信智能机器人长连接 |
| UUID | uuid (v4) | 流式消息 stream.id 和请求 req_id |
| 前端 | 原生 HTML + CSS + JS | 单页面，通过 Axum ServeDir 静态托管 |

## 2. 系统架构

```
┌─────────────────────────────────────────────────┐
│                   入口层                          │
│  main.rs: CLI (stock / stock serve / stock bot / stock history) │
└──┬───────┬──────────┬──────────┬──────────┘
   │       │          │          │
┌──▼──┐ ┌──▼──┐ ┌─────▼─────┐ ┌──▼──┐
│ CLI │ │ Web │ │ Bot 双向  │ │历史 │
│分析 │ │ HTTP│ │ WebSocket │ │查询 │
└──┬──┘ └──┬──┘ └─────┬─────┘ └─────┘
          │              │
    ┌─────▼──────────────▼─────┐
    │      业务调度层            │
    │  analyze_single()         │
    │  并发控制 (Semaphore)      │
    └─┬──────┬──────┬──────┬───┘
      │      │      │      │
  ┌───▼──┐ ┌▼──┐ ┌─▼──┐ ┌▼────┐
  │数据层│ │指标│ │LLM │ │通知 │
  │Multi │ │计算│ │分析│ │推送 │
  │Provdr│ │   │ │    │ │    │
  └──┬───┘ └───┘ └────┘ └─────┘
     │
  ┌──▼──────────────┐
  │ 数据源 fallback  │
  │ TickFlow         │
  │ → 东方财富        │
  │ → Tushare        │
  │ → 雪球(AkShare)  │
  │ → YFinance       │
  └──────────────────┘
```

## 3. 模块设计

### 3.1 配置模块 (`config.rs`)

- **Config 结构体**：聚合所有环境变量（股票列表、LLM 参数、通知渠道、并发数）
- **多路径 .env 搜索**：当前目录 → 二进制目录 → `~/.config/stock-ai/` → `~/Library/Application Support/stock-ai/` (macOS) → 用户主目录
- **手动解析**：不依赖 dotenv crate，自行按行解析 `KEY=VALUE`，仅设置未被覆盖的变量
- **CLI 覆盖**：`override_from_args()` 用命令行参数覆盖环境变量
- **校验**：`validate()` 检查股票列表非空、非 dry-run 时 LLM Key 已配置

### 3.2 数据层 (`data.rs` + `data/`)

**抽象接口** (`DataProvider` trait)：
```rust
async fn get_klines(&self, code: &str, days: u32) -> Result<Vec<KLine>>
async fn get_quote(&self, code: &str) -> Result<Quote>
async fn get_stock_info(&self, code: &str) -> Result<StockInfo>
fn name(&self) -> &str
```

**MultiProvider**：持有 `Vec<Box<dyn DataProvider>>`，按序尝试直到成功，所有数据源失败后返回 `SourceUnavailable` 错误。

**市场识别** (`Market::from_code`)：通过代码特征自动判断：
- 6 位纯数字 → A 股
- SH/SZ 前缀 → A 股
- HK 前缀 / 5 位纯数字 → 港股
- 1-5 位纯字母 → 美股

**数据源适配：**

| 数据源 | 提供商 | 市场覆盖 | 认证 | 实现特点 |
|--------|--------|----------|------|----------|
| TickFlow | tickflow.org | A 股 | TICKFLOW_API_KEY | columnar JSON，时间戳转日期 |
| 东方财富 | eastmoney.com | A 股/港股 | 免费无需认证 | secid 格式转换，CSV K 线 |
| Tushare | tushare.pro | A 股/港股 | TUSHARE_TOKEN | 通用 JSON-RPC 风格调用 |
| 雪球(AkShare) | xueqiu.com | A 股 | 免费 | 仅行情，K 线返回空 |
| YFinance | Yahoo Finance | 美股/港股/部分A股 | 免费 | chart API，美股优先 |

**关键数据结构：**
- `KLine`: 日期/开高低收/量/额
- `Quote`: 价格/涨跌/涨跌幅/量/额/开高低收/昨收
- `StockInfo`: 代码/名称/市场/上市日期

### 3.3 技术指标模块 (`indicator.rs`)

每个指标提供 `from_klines(&[KLine]) -> Self` 构造函数和判断方法：

| 指标 | 计算参数 | 判断方法 |
|------|----------|----------|
| MA | 5/10/20/60 日 | `is_bullish()` (多头排列), `deviation_rate()` |
| MACD | EMA12/EMA26/DEA9 | `is_golden_cross()`, `is_death_cross()` |
| KDJ | 9 日 RSV → K/D/J | `is_overbought()` (>80), `is_oversold()` (<20) |
| RSI | 6/12/24 日 | `is_overbought()` (>70), `is_oversold()` (<30) |
| 布林带 | MA20 ± 2σ | `is_breaking_upper()`, `is_breaking_lower()` |
| 量比 | 5日均量 / 今日量 | `is_increasing` (>1.5) |

`TechnicalIndicators` 聚合所有指标，提供 `check_report()` 生成检查清单。

### 3.4 LLM 模块 (`llm.rs` + `llm/prompt.rs`)

**LlmClient**：
- 向 OpenAI 兼容 API 发送 Chat Completion 请求
- `/chat/completions` POST，Bearer Token 鉴权
- Temperature 0.7，超时 120s

**Prompt 构建** (`prompt.rs`)：
- 注入：股票信息、实时行情、技术指标、近 30 日 K 线表、新闻舆情、检查清单
- 输出格式要求：一句话结论 → 关键价位 → 操作建议 → 风险等级 → 分析要点
- 策略约束：严进策略（不追高、乖离率 > 5% 不买）、多头排列优先、缩量回踩买点

**结果解析** (`AnalysisResult::parse`)：
1. 尝试 JSON 直接反序列化
2. 失败则按 Markdown 标题逐字段提取
3. 价格数字用 Regex 提取（过滤日期等干扰项）
4. 字段缺失时用启发式方法回填（如从全文判断买入/卖出/观望）

**AnalysisResult 结构：**
- 结论/买入价/止损价/目标价/操作建议/风险等级/分析要点/检查清单

### 3.5 新闻模块 (`news.rs`)

- **Anspire API**：`GET /api/ntsearch/search`，Bearer Token 鉴权
- 搜索 query：`"{code} {name} 股票 新闻"`
- 返回 `NewsItem`：标题/URL/相关度评分/日期/内容摘要
- `format_news_for_prompt()`：格式化为编号列表（标题 + 日期 + 来源 + 摘要）

### 3.6 通知模块 (`notify.rs`)

**渠道识别**：根据 Webhook URL 域名自动判断 `Channel` 枚举（Wechat/Feishu/Dingtalk/Custom）。

**各渠道适配：**
- 企业微信：`msgtype: "text"` 或 `"markdown"` → POST JSON
- 飞书：`msg_type: "text"` + `content.text` → POST JSON
- 钉钉：`msgtype: "text"` 或 `"markdown"`（含 title） → POST JSON
- 自定义：`{"text": "..."}` + 可选 Bearer Token

**报告格式化** (`format_report`)：Markdown 模板（emoji标题 + 结论 + 价位 + 操作 + 风险 + 免责声明）。

### 3.7 存储模块 (`storage.rs`)

**SQLite 表设计：**

```sql
CREATE TABLE analysis_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    code TEXT NOT NULL,
    name TEXT,
    summary TEXT,
    buy_price REAL,
    stop_loss REAL,
    target_price REAL,
    action TEXT,
    risk_level TEXT,
    raw_response TEXT,
    created_at TEXT DEFAULT (datetime('now','localtime'))
);
CREATE INDEX idx_code ON analysis_history(code);
CREATE INDEX idx_created ON analysis_history(created_at);

CREATE TABLE config (
    key TEXT PRIMARY KEY,
    value TEXT,
    updated_at TEXT DEFAULT (datetime('now','localtime'))
);
```

**连接管理**：`Mutex<Connection>` 保证线程安全（SQLite 单写多读模式）。

**操作**：`save_analysis`、`get_history`（全量/按代码）、`delete_history`、`clear_history`、`save_config`、`get_config`。

### 3.8 Web 模块 (`web.rs`)

**路由：**

| 方法 | 路径 | 功能 |
|------|------|------|
| GET | `/api/health` | 健康检查 |
| GET | `/api/history?limit=50` | 历史记录列表 |
| GET | `/api/history/{code}` | 按代码筛选历史 |
| POST | `/api/analyze?code=xxx&dry_run=false` | 触发分析 |
| POST | `/api/ask` | AI 追问（JSON body: code + question） |
| Fallback | `/*` | 静态文件（ServeDir "web"） |

**AppState**：Arc 共享的 Storage + MultiProvider + LlmClient + NewsClient + TickFlowProvider。

**追问功能 (`/api/ask`)**：拉取行情 + 技术指标 + 近 5 日 K 线 + 10 条新闻 → 构建上下文 Prompt → LLM 回答。

**前端页面** (`web/index.html`)：单页 HTML，调用上述 API，实现仪表盘 + 在线分析 + 历史查询。

### 3.9 智能机器人模块 (`wxbot.rs`)

企业微信智能机器人 WebSocket 长连接，实现双向交互式股票分析。

**连接方式：** `wss://openws.work.weixin.qq.com`（WebSocket TLS）

**认证方式：** BotID + Secret 发送 `aibot_subscribe` 命令完成身份校验。

**消息协议：**

所有消息均为 JSON，统一格式：
```json
{"cmd": "<命令>", "headers": {"req_id": "<UUID>"}, "body": {...}}
```

| cmd | 方向 | 说明 |
|-----|------|------|
| `aibot_subscribe` | 本地→服务端 | 订阅认证（BotID+Secret） |
| `aibot_msg_callback` | 服务端→本地 | 用户消息回调（text/image/voice/mixed） |
| `aibot_event_callback` | 服务端→本地 | 事件回调（enter_chat 进入会话等） |
| `aibot_respond_msg` | 本地→服务端 | 回复消息（text/markdown/stream/template_card） |
| `ping` | 本地→服务端 | 应用层心跳（30 秒间隔） |

**流式消息机制：**

分析过程分阶段推送，带相同 `stream.id`：

```
阶段1: "正在获取 600519 行情..."                  [finish=false]
阶段2: "600519 贵州茅台 现价 1405.00\nK线数据..."   [finish=false]
阶段3: "正在调用 AI 模型进行分析..."               [finish=false]
阶段4: [完整分析报告]                              [finish=true]
```

- `stream.id`：UUID v4，关联同一条消息的所有分片
- `finish: false`：内容可被后续推送刷新覆盖
- `finish: true`：最终消息，10 分钟内必须设置（超时自动结束）
- `feedback.id`：用户反馈追踪 ID，仅在 `finish: true` 时携带

**消息路由：**

```rust
dispatch(raw) → match cmd {
    "aibot_msg_callback"  → handle_message() → extract_stock_code() → run_analysis() → stream reply
    "aibot_event_callback" → handle_event() → enter_chat → send_text(欢迎语)
    _                     → // subscribe ACK 或未知命令
}
```

**股票代码识别** (`extract_stock_code`)：
- A 股：`\b(60\d{4}|00\d{4}|30\d{4})\b` — 6 位数字
- 港股：`\b(hk\d{4,5})\b` — hk 前缀 + 4-5 位数字
- 美股：`\b([A-Z]{2,5})\b` — 2-5 位大写字母（排除 AI/LLM/API 等常见停用词）

**容错机制：**
- 连接断开 → 5 秒后自动重连（`run()` 外层 loop）
- 发送失败 → 日志记录，不中断消息循环
- 解析失败 → 返回原始 LLM 回复前 1000 字

**AppState 依赖：** `Arc<MultiProvider>` + `Option<Arc<LlmClient>>` + `Option<Arc<NewsClient>>`

## 4. 核心数据流

### 4.1 单股分析流程 (`analyze_single`)

```
用户输入股票代码
       │
  ┌────▼────┐
  │ 获取行情  │──MultiProvider.get_quote()──→ 失败则终止
  └────┬────┘
       │
  ┌────▼────┐
  │ 获取K线  │──MultiProvider.get_klines(30)──→ 失败返回空，继续
  └────┬────┘
       │
  ┌────▼────┐
  │ 搜索新闻  │──NewsClient.search_stock_news(5)──→ 失败返回空文本
  └────┬────┘
       │
  ┌────▼────┐
  │ 构建Prompt│──prompt::build_analysis_prompt()
  └────┬────┘
       │
  ┌────▼────┐
  │ 调用LLM  │──LlmClient.chat_simple()
  └────┬────┘
       │
  ┌────▼────┐
  │ 解析结果  │──AnalysisResult::parse()
  └────┬────┘
       │
       ▼
   返回结果 → 保存数据库 → 发送通知
```

### 4.2 批量分析

```
Config.stocks → 遍历 → tokio::spawn × N
                         │
                    Semaphore(MAX_WORKERS) 控制并发
                         │
                    每只股票独立执行 analyze_single
                         │
                    join_all → 收集结果 → 格式化报告 → 发送通知
```

## 5. 并发模型

- **Tokio 多线程运行时**：`#[tokio::main]`
- **信号量限流**：`Arc<Semaphore>` 控制同时进行的数据请求数（默认 3，可配）
- **共享状态**：`Arc<T>` 包装 Storage / MultiProvider / LlmClient / NewsClient
- **Mutex 保护**：SQLite Connection 用 `Mutex<Connection>` 保证单写

## 6. 错误处理策略

- 每个模块定义独立 Error 枚举（`thiserror::Error`）
- 数据源获取失败 → 降级到下一个数据源，日志 warn 级别
- LLM 调用失败 → 日志 error，不影响其他股票分析
- 新闻获取失败 → 返回空文本，不阻塞分析流程
- 通知发送失败 → 日志 error，不重试
- 数据库写入失败 → 日志 warn，不阻塞继续分析

## 7. 部署方案

| 方式 | 步骤 |
|------|------|
| 本地编译 | `cargo build --release` → `cp target/release/stock-ai ~/.local/bin/stock` |
| 首次配置 | `cp .env.example .env` → 编辑填入 API Key |
| 定时运行 | `crontab -e` 添加 `*/30 9-15 * * 1-5 stock -s 600519 --no-notify` |
| Web 常驻 | `stock serve --port 8080` 或配置 systemd / launchd |

## 8. 扩展规划（技术方向）

| 功能 | 技术方案 |
|------|----------|
| F10 定时任务 | 集成 `tokio-cron-scheduler`，在 Web 进程中运行定时分析 |
| F11 K 线图表 | 接入轻量 canvas 库（如 lightweight-charts）渲染 OHLC |
| F12 数据管理 | SQL 清理策略 + CSV 序列化导出 + VACUUM 备份 |
| F13 策略回测 | 按规则模拟逐日买卖，计算收益曲线和统计指标 |
| F14 更多指标 | 新增 WR/OBV/ATR impl，指标打分加权共振 |
| F15 多新闻源 | RSS feed 解析作为 fallback，简单关键词情感打分 |
| F16 自选股分组 | config 表存分组 JSON，Web 端 CRUD |
| F17 Web 配置 | `/api/config` 读写接口 + 前端表单，修改后触发重载 |

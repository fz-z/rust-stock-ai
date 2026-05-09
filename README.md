# Stock AI - 轻量级股票智能分析工具

基于 Rust 的股票智能分析工具，支持 CLI、Web 页面、多渠道通知。一条命令完成 **行情获取 → 技术指标 → LLM 分析 → 结果推送** 全流程。

## 快速开始

### 1. 安装

```bash
cd ~/rust-stock-ai
cargo build --release
cp target/release/stock-ai ~/.local/bin/stock

# 确保 ~/.local/bin 在 PATH 中（~/.zshrc）
export PATH="$HOME/.local/bin:$PATH"
```

### 2. 配置

```bash
cp .env.example .env
# 编辑 .env，填入 API Key
```

| 环境变量 | 说明 | 必需 |
|----------|------|------|
| `STOCK_LIST` | 关注股票代码，逗号分隔 | ✅ |
| `OPENAI_API_KEY` | LLM API Key（OpenAI 兼容） | ✅ |
| `OPENAI_BASE_URL` | API 地址，默认 OpenAI | 可选 |
| `OPENAI_MODEL` | 模型名称，默认 gpt-4o-mini | 可选 |
| `TICKFLOW_API_KEY` | A 股实时行情 + 大盘指数 | 可选 |
| `TUSHARE_TOKEN` | A 股 K 线增强 + 基本面 | 可选 |
| `ANSPIRE_API_KEY` | 实时新闻舆情搜索 | 可选 |
| `WECHAT_WEBHOOK_URL` | 企业微信群机器人通知 | 可选 |
| `FEISHU_WEBHOOK_URL` | 飞书群机器人通知 | 可选 |
| `CUSTOM_WEBHOOK_URLS` | 自定义 Webhook 通知 | 可选 |
| `WX_BOT_ID` / `WX_BOT_SECRET` | 企业微信智能机器人长连接 | 可选 |

### 3. 运行

```bash
# CLI 分析
stock -s 600519                    # 分析单只
stock -s 600519,000001             # 分析多只
stock                               # 分析 STOCK_LIST 中全部

# 查看历史
stock history                       # 最近 20 条
stock history -c 600519 --limit 50  # 按代码筛选

# 启动企业微信智能机器人（双向交互）
stock bot

# 查看大盘指数
stock market

# 板块推荐
stock recommend --sector 白酒
stock recommend --sector BK0477 -n 2

# 启动 Web 服务（浏览器打开 http://localhost:8080）
stock serve
stock serve --port 3000
```

### 命令行选项

| 选项 | 说明 |
|------|------|
| `-s, --stocks <LIST>` | 股票代码，逗号分隔 |
| `--debug` | 打印详细日志 |
| `--dry-run` | 仅拉取数据，跳过 LLM 分析 |
| `--no-notify` | 跳过通知推送 |
| `--workers <N>` | 并发数，默认 3 |

## 功能概览

整个分析流程：**行情数据 → 技术指标计算 → 新闻舆情搜索 → LLM 分析 → 结果推送 + 本地存储**。CLI 和 Web 模式共享同一套后端逻辑。

### 数据获取
- 支持 A 股、港股、美股，自动识别代码所属市场
- 5 个数据源链式 fallback：TickFlow → 东方财富 → Tushare → 雪球 → YFinance
- 任一数据源失败自动降级到下一个，保证可用性

### 技术指标

定价单只时计算 6 类指标，并生成检查清单：

| 指标 | 计算内容 | 周期 | 用途 |
|------|---------|------|------|
| **MA 均线** | MA5、MA10、MA20、MA60 | 5/10/20/60 日 | 多头排列判断（MA5>MA10>MA20）、乖离率 |
| **MACD** | DIF、DEA、柱线 | 12/26 日 EMA | 金叉/死叉信号、多空方向 |
| **KDJ** | K、D、J 值 | 9 日 | 超买（K>80）/ 超卖（K<20）判断 |
| **RSI** | RSI6、RSI12、RSI24 | 6/12/24 日 | 超买（>70）/ 超卖（<30）判断 |
| **布林带** | 上轨、中轨(MA20)、下轨 | 20 日，2σ | 突破上轨/下轨判断 |
| **量比** | 近 5 日均量 vs 当日量 | 5 日 | 放量（>1.5）/ 缩量判断 |

### 五线开花均线策略（`src/strategy.rs`）

基于 MA10/30/60/90/120 五条均线的趋势跟踪策略，识别三段式买点：

```
均线粘合（蓄势） → 倚天剑突破（启动） → 回踩确认（黄金坑买点）
```

**第一阶段 — 均线粘合：** 五条均线在低位紧密贴合，间距 < 1.5%。筹码高度集中，即将选择方向。

**第二阶段 — 倚天剑突破：** MA30（即"倚天剑"，主力资金生命线）从下方金叉上穿其他粘合均线，突破信号确立。

**第三阶段 — 回踩确认：** 突破后缩量回踩 MA30 支撑（价格在 MA30 ±2% 以内），成交量低于突破日。主力洗盘结束，最佳买点。

**止损：** 收盘价跌破 MA30 超过 2% 即止损离场。内置回测引擎，可验证策略历史表现。

### LLM 分析
- 兼容 OpenAI API 协议，支持 DeepSeek、通义千问、Ollama 等
- 结构化 Prompt 注入行情 + 指标 + K 线 + 新闻，输出结论/价位/操作/风险
- Web 端支持追问：结合实时数据上下文自由问答

### 新闻舆情
- Anspire 实时搜索股票相关新闻，支持按相关度排序
- 搜索结果自动格式化注入分析 Prompt，辅助判断市场情绪

### 大盘复盘
- 通过 TickFlow 拉取 7 大指数：上证、深证、创业板、科创50、上证50、沪深300、中证500
- 生成 Markdown 表格报告，合并到通知消息中

### 板块推荐（`stock recommend`）

- 按行业板块自动筛选优质股：技术面打分初筛 → LLM 横向对比精选
- 支持板块名称（白酒）或东方财富板块代码（BK0477）
- 数据源：东方财富免费板块 API 优先，Tushare 行业分类 fallback
- 打分维度：趋势、动量、超买超卖、量价、乖离（满分 100 分）

### 通知推送
- 支持企业微信、飞书、钉钉、自定义 Webhook 四种渠道
- 根据 Webhook URL 自动识别渠道类型，适配各自消息格式
- 推送报告含个股结论、关键价位、操作建议、风险等级

### 智能机器人（`stock bot`）

基于企业微信智能机器人 + WebSocket 长连接，无需公网服务器即可实现双向交互：

- **消息接入**：用户在企业微信或个微（微信插件）中发消息 → 实时推送到本地
- **流式回复**：分析过程中分阶段更新进度（行情→K线→新闻→AI分析）
- **自动重连**：断线后 5 秒自动重连，30 秒心跳保活
- **智能识别**：自动从消息中提取股票代码（A股/港股/美股）
- **进入欢迎**：用户首次进入机器人单聊时自动发送使用指引

### Web 页面（`stock serve`）

| 页面功能 | 说明 |
|----------|------|
| 在线分析 | 输入股票代码，实时拉取数据并调用 LLM 分析 |
| 历史记录 | 查看过往分析结果，支持按代码筛选 |
| AI 追问 | 针对某只股票，基于实时行情和指标自由提问 |
| dry-run 模式 | 仅查看行情和指标，不消耗 LLM 额度 |

### 数据存储
- 所有分析结果自动保存到 SQLite（当前目录 `data.db`）
- 支持按代码、时间范围查询历史记录
- 详细表结构见 [技术方案文档](docs/design.md#37-存储模块-storagers)

## 推荐 LLM 配置

```bash
# DeepSeek（性价比高）
OPENAI_API_KEY=sk-xxx
OPENAI_BASE_URL=https://api.deepseek.com
OPENAI_MODEL=deepseek-chat

# 阿里通义千问
OPENAI_API_KEY=sk-xxx
OPENAI_BASE_URL=https://dashscope.aliyuncs.com/compatible-mode/v1
OPENAI_MODEL=qwen-plus

# 本地 Ollama（免费）
OPENAI_API_KEY=ollama
OPENAI_BASE_URL=http://localhost:11434/v1
OPENAI_MODEL=qwen3:4b
```

## 项目结构

```
rust-stock-ai/
├── Cargo.toml
├── README.md
├── docs/
│   ├── requirements.md       # 项目需求文档
│   └── design.md             # 技术方案文档
├── web/
│   └── index.html            # Web 前端
└── src/
    ├── main.rs               # CLI 入口 + 子命令
    ├── lib.rs                # 库导出
    ├── config.rs             # 配置加载（多路径搜索 .env）
    ├── data.rs               # 数据源调度中心 + DataProvider trait
    ├── data/
    │   ├── tickflow.rs       # TickFlow（A 股行情 + 大盘指数）
    │   ├── eastmoney.rs      # 东方财富（免费 A 股/港股）
    │   ├── tushare.rs        # Tushare（A 股 K 线增强）
    │   ├── akshare.rs        # 雪球（A 股兜底）
    │   ├── sector.rs         # 板块数据（东方财富 + Tushare fallback）
    │   └── yfinance.rs       # YFinance（美股/港股兜底）
    ├── llm.rs                # LLM 客户端 + 结果解析
    ├── llm/
    │   └── prompt.rs         # 分析 Prompt 模板
    ├── indicator.rs          # 技术指标（MA/MACD/KDJ/RSI/布林带/量比）
    ├── news.rs               # Anspire 新闻搜索
    ├── notify.rs             # 多渠道通知推送
    ├── pipeline.rs           # 共享分析流水线
    ├── recommend.rs          # 板块推荐引擎
    ├── strategy.rs           # 五线开花均线策略
    ├── storage.rs            # SQLite 持久化
    ├── web.rs                # Axum Web 服务（含 /api/recommend）
    └── wxbot.rs              # 企业微信智能机器人 WebSocket
```

## 定时运行

```bash
# 每个交易日 9:30-15:00 每 30 分钟分析一次
crontab -e
*/30 9-15 * * 1-5 cd ~/rust-stock-ai && stock --no-notify
```

## License

MIT

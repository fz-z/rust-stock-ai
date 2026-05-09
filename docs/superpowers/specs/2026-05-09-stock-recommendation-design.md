# 股票推荐功能设计

## 概述

从指定行业板块中自动筛选优质股，技术面打分初筛 + LLM 横向对比精选，输出 2-3 只推荐标的。

## 接口

### CLI

```bash
stock recommend --sector 白酒          # 板块名称
stock recommend --sector BK0477        # 板块代码（东方财富）
stock recommend --sector 白酒 -n 2     # 指定推荐数量（默认 3）
```

### API

```
POST /api/recommend
{ "sector": "白酒", "count": 3 }
```

响应：

```json
{
  "ok": true,
  "data": {
    "sector": "白酒",
    "total": 24,
    "recommendations": [
      {
        "code": "600519", "name": "贵州茅台", "score": 88,
        "price": 1600.00, "change_pct": 1.2,
        "reason": "多头排列+MACD金叉+缩量回踩", "action": "买入",
        "risk_level": "低", "buy_price": 1580, "stop_loss": 1540, "target_price": 1700
      }
    ]
  }
}
```

失败响应遵循现有 `{ ok: false, error: "..." }` 格式。

## 模块设计

### 1. `data/sector.rs` — 板块数据

**`SectorProvider` trait：**
- `get_sector_stocks(sector: &str) -> Result<Vec<String>, DataError>` — 按名称或代码获取成分股
- `search_sectors(keyword: &str) -> Result<Vec<SectorInfo>, DataError>` — 模糊搜索板块

**`SectorInfo` 结构体：** `code, name, stock_count`

**东方财富实现（优先）：**
- 板块搜索：`searchadapter.eastmoney.com/api/suggest/get` 将名称解析为 BK 代码
- 成分股：`push2.eastmoney.com/api/qt/clist/get` 按 BK 代码拉取全部成分股
- 无需 API Key

**Tushare 实现（fallback）：**
- 调用 `concept_detail` API，需 TUSHARE_TOKEN

**`MultiSectorProvider`：** 按序 fallback，与现有 `MultiProvider` 模式一致。

### 2. `recommend.rs` — 推荐引擎

**技术面打分（5 维度各 20 分，满分 100）：**

| 维度 | 满分条件 | 半分条件 |
|------|---------|---------|
| 趋势 | MA5>MA10>MA20 多头排列 | MA5>MA10 |
| 动量 | MACD 红柱 | DIF>DEA |
| 超买超卖 | RSI 30-70 | 20-30 或 70-80 |
| 量价 | 量比 0.8-2.0 | 放量不极端 |
| 乖离 | 乖离率 <5% | 5%-10% |

打分仅需行情数据（Quote），无需 K 线，保证初筛效率。

**推荐流水线（`run_recommend`）：**
1. `resolve_sector(sector)` — 名称/代码解析为板块，获取成分股列表
2. `batch_get_quotes()` — 并发获取所有成分股行情（Arc<Semaphore> 控制并发）
3. `score_all()` — 技术面打分，排序，取 Top 5
4. `batch_get_klines()` — 获取 Top 5 的 K 线 + 技术指标 + 新闻
5. `llm_deep_analyze()` — LLM 横向对比 5 只，推荐 2-3 只

**LLM Prompt 模板（横向对比模式）：**
- 输入 5 只候选股的全部数据（行情、指标、得分、新闻）
- 要求 LLM 选出 2-3 只，每只给出：推荐理由、关键价位、操作建议、风险等级
- 输出 JSON 格式，便于解析

**降级策略：**
- LLM 不可用 → 直接返回 Top N 技术面排名 + 指标摘要
- 板块成分股 ≤ 5 只 → 全量进入 LLM 分析
- 单只股票数据失败 → 跳过该股，不阻断整体流程
- 板块名称匹配失败 → 返回模糊搜索结果建议

## 数据流

```
用户输入 sector
    │
    ▼
SectorProvider::get_sector_stocks()
    │  (东方财富 → Tushare fallback)
    ▼
Vec<String> (板块成分股列表)
    │
    ▼
并发获取 Quote（每只）→ 技术面打分 → 排序取 Top 5
    │
    ▼
并发获取 KLine + 指标 + 新闻（Top 5 每只）
    │
    ▼
LLM Prompt（横向对比）
    │
    ▼
解析 → 输出 Top N 推荐
```

## 测试

- 打分引擎单元测试：各维度计分逻辑、边界值
- 板块解析单元测试：名称匹配、代码直传、未知板块
- 东方财富 API mock 测试
- 降级路径测试：LLM 不可用、板块无成分股、单只数据失败

## 不做什么

- 不支持跨板块推荐（可以后续加 `--sectors 白酒,新能源`）
- 不做基本面/财务数据筛选（当前数据源无此能力）
- 不做回测验证
- 不在第一阶段支持港股/美股板块（东方财富板块体系以 A 股为主）

## 实施结果

### 新增文件

| 文件 | 内容 |
|------|------|
| `src/data/sector.rs` | `SectorProvider` trait + 东方财富实现 + Tushare fallback + `MultiSectorProvider` |
| `src/recommend.rs` | 技术面打分引擎（5 维度 100 分）+ 推荐流水线 + LLM 横向对比 Prompt |

### 修改文件

| 文件 | 改动 |
|------|------|
| `src/data.rs` | 添加 `pub mod sector;` |
| `src/lib.rs` | 添加 `pub mod recommend;` + 重新导出 `MultiSectorProvider`、`run_recommend` 等 |
| `src/main.rs` | `Command::Recommend` 子命令 + `serve` 模式初始化 `MultiSectorProvider` |
| `src/web.rs` | `AppState` 增加 `sector` 字段 + `POST /api/recommend` 路由和处理函数 |

### 使用方式

```bash
# CLI
stock recommend --sector 白酒              # 板块名称
stock recommend --sector BK0477 -n 2      # 板块代码 + 指定数量

# API
curl -X POST localhost:8080/api/recommend \
  -H "Content-Type: application/json" \
  -d '{"sector":"白酒","count":3}'
```

### 验证结果

- `cargo check` — 通过
- `cargo test` — 21 测试全部通过（含 4 个新增：3 个打分 + 1 个板块解析）
- `cargo clippy` — 无新增 lint 问题
- `stock recommend --help` — CLI 帮助正常显示

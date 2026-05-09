## Context

当前 `web/index.html` 是单文件内联 HTML/CSS/JS，包含三个卡片（触发分析、智能问答、分析历史）。`src/web.rs` 提供 4 个 API 端点。页面无图表、无实时行情，用户需借助外部工具查看 K 线和盯盘。

本次设计在现有单文件架构上渐进增强：新增 2 个后端端点 + 前端 2 个卡片。

## Goals / Non-Goals

**Goals:**
- 提供 K 线蜡烛图（ECharts），含 MA 叠加和成交量副图，30/60/90 日可切换
- 提供自选股行情看板，批量展示实时价格和涨跌幅，定时刷新
- 保持零构建工具、纯 CDN 引入的外部依赖策略
- API 设计遵循现有模式（JSON 响应、`ok/error` 结构）

**Non-Goals:**
- 不拆分为多文件前端工程（保持单 HTML 文件）
- 不引入 WebSocket 实时推送（用轮询替代）
- 不修改现有卡片的功能逻辑

## Decisions

### D1: ECharts vs Canvas 手写 vs TradingView Lightweight Charts

**选择 ECharts 5.x CDN**

- ECharts 内置 candlestick 系列，原生支持十字光标、缩放、tooltip
- 中文生态好，金融图表 demo 丰富
- 通过 CDN 单标签引入，零构建工具，与现有架构一致
- 替代方案：Canvas 手写工作量太大；TradingView 库 API 复杂，对精简需求过度

### D2: 前端计算 MA vs 后端计算

**选择前端计算 MA**

- MA 计算简单（滑动窗口求和），后端 K 线数据量小（最多 110 条），前端毫秒级完成
- 后端返回原始 K 线，职责更单一，API 更通用
- 切换 30/60/90 日不需要重新请求（一次性拉取 max(days)+20 条）

### D3: 行情轮询 vs WebSocket

**选择 HTTP 轮询（30s 间隔）**

- 当前项目无 WebSocket 基础设施
- 股票行情本身有延迟（A 股 3 秒一批），30s 轮询已足够
- 请求量大时可考虑增加轮询间隔或加 Cache

### D4: 自选股来源

**复用 `STOCK_LIST` 环境变量**

- 已有配置，CLI 和 Web 保持一致
- 通过环境变量控制，无需新建配置

## Risks / Trade-offs

- ECharts 库 ~1MB，首次加载稍慢 → CDN 缓存 + 页面已非首屏应用，可接受
- 30s 轮询对服务端有轻度压力 → 仅拉取行情（轻量），不拉 K 线
- 单 HTML 文件持续膨胀 → 当前 180 行 → ~400 行，仍在可维护范围内

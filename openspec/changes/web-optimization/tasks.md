## 1. 后端 — K线数据API

- [ ] 1.1 添加 `GET /api/klines/{code}` 路由到 `src/web.rs` router 函数
- [ ] 1.2 添加 `KlinesQuery` (days参数, 默认30, clamp 1-365) 和 `KlinesResponse` / `KlineItem` 结构体
- [ ] 1.3 实现 `get_klines` handler：调用 `provider.get_klines()`，映射到 JSON 响应
- [ ] 1.4 `cargo build` 编译通过，`curl localhost:8080/api/klines/600519?days=5` 验证返回正确 JSON

## 2. 后端 — 自选股批量行情API

- [ ] 2.1 添加 `GET /api/watchlist` 路由到 `src/web.rs`
- [ ] 2.2 添加 `WatchlistResponse` 结构体（quotes: Vec）
- [ ] 2.3 实现 `get_watchlist` handler：从 `STOCK_LIST` 环境变量读取代码列表，并发获取行情（best-effort，单只失败不中断）
- [ ] 2.4 `cargo build` 编译通过，`curl localhost:8080/api/watchlist` 验证返回批量行情

## 3. 前端 — 页面布局重组

- [ ] 3.1 在 `<style>` 中新增 `.watchlist`、`.stock-chip`、`.quote-board` 样式
- [ ] 3.2 将页面卡片重新排序：行情看板 → K线图表 → 触发分析 → 智能问答 → 分析历史
- [ ] 3.3 `<head>` 中引入 ECharts 5.6.0 CDN (`<script src="https://cdn.jsdelivr.net/npm/echarts@5.6.0/dist/echarts.min.js">`)

## 4. 前端 — K线图表卡片

- [ ] 4.1 添加 K线图表卡片 HTML：标题栏含 30/60/90 日按钮 + 股票代码输入 + 查看按钮 + `<div id="kline-chart">` 容器
- [ ] 4.2 实现 `calcMA(data, period)` 函数（前端滑动窗口计算均线）
- [ ] 4.3 实现 `renderChart(rawData, days)` 函数：ECharts candlestick + MA5/MA10/MA20 line + volume bar，双 grid 布局
- [ ] 4.4 实现 `loadChart(code, days)` 异步函数：调用 `/api/klines/{code}?days=...` 并调用 renderChart
- [ ] 4.5 绑定按钮事件：范围切换（30/60/90）、股票代码输入回车/点击查看
- [ ] 4.6 绑定 `window.resize` 事件调用 `chart.resize()`
- [ ] 4.7 页面加载时默认展示 600519 30日K线

## 5. 前端 — 自选股行情看板

- [ ] 5.1 添加行情看板卡片 HTML：`<div class="quote-board">` 容器
- [ ] 5.2 实现 `loadWatchlist()` 函数：调用 `/api/watchlist`，渲染为 `.stock-chip` 列表，红涨绿跌着色
- [ ] 5.3 实现点击股票卡片切换 K线图表功能
- [ ] 5.4 实现 `setInterval` 30s 定时刷新（仅刷新行情，不重载图表）
- [ ] 5.5 页面加载时调用 `loadWatchlist()`

## 6. 验证

- [ ] 6.1 `cargo clippy` 无新增警告
- [ ] 6.2 浏览器验证：行情看板展示、K线图渲染、30/60/90切换、股票代码切换、tooltip十字光标、窗口缩放自适应、30s自动刷新

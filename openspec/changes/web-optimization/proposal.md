## Why

当前 Web 仪表盘功能单薄，仅有三个基础卡片（触发分析、智能问答、分析历史），缺少可视化图表和实时行情展示。用户需要离开页面查看其他工具才能了解价格走势，体验割裂。本次优化将 K 线图表和实时行情引入仪表盘，使其成为真正可用的盯盘工具。

## What Changes

- 新增 K 线图表卡片，使用 ECharts 绘制蜡烛图 + MA5/MA10/MA20 均线 + 成交量副图，支持 30/60/90 日切换
- 新增 `/api/klines/{code}` 端点，返回结构化 K 线 JSON 数据
- 新增 `/api/watchlist` 端点，批量返回自选股实时行情
- 新增自选股行情看板卡片，顶部展示自选股列表及实时价格/涨跌幅，定时刷新
- 优化页面整体布局和信息层次，将高频使用的行情和图表置于顶部

## Capabilities

### New Capabilities
- `kline-chart`: K 线蜡烛图图表，含 MA 均线叠加、成交量副图、时间范围切换
- `watchlist-quote`: 自选股实时行情看板，批量刷新、涨跌着色

### Modified Capabilities
<!-- None - no existing specs to modify -->

## Impact

- `src/web.rs`: 新增 2 个 API 端点 (`/api/klines/{code}`, `/api/watchlist`)
- `web/index.html`: 新增 K 线图表卡片 + 行情看板卡片，重新组织页面布局
- 新增 CDN 依赖: ECharts 5.6.0

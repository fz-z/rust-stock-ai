## ADDED Requirements

### Requirement: 自选股批量行情API

The system SHALL provide an HTTP endpoint that returns real-time quotes for all stocks in the configured watchlist.

#### Scenario: 成功获取批量行情
- **WHEN** client sends `GET /api/watchlist` and `STOCK_LIST` env var is set to "600519,000001"
- **THEN** system returns `{ ok: true, data: { quotes: [...] } }` where each quote item contains `code`, `name`, `price`, `change`, `change_percent`

#### Scenario: 未配置自选股
- **WHEN** client sends `GET /api/watchlist` and `STOCK_LIST` env var is empty or not set
- **THEN** system returns `{ ok: true, data: { quotes: [] } }`

#### Scenario: 部分股票获取失败
- **WHEN** client sends `GET /api/watchlist` and one of the stocks has an error
- **THEN** system skips the failed stock and returns quotes for the successful ones only (best-effort)

### Requirement: 行情看板展示

The system SHALL display a watchlist quote board at the top of the dashboard showing all configured stocks.

#### Scenario: 行情看板渲染
- **WHEN** page loads with watchlist data
- **THEN** a row of stock cards is displayed, each showing code, name, price, change amount, and change percentage

#### Scenario: 涨跌着色
- **WHEN** a stock's change_percent is positive
- **THEN** the card background or text is tinted red (up)

#### Scenario: 涨跌着色跌
- **WHEN** a stock's change_percent is negative
- **THEN** the card background or text is tinted green (down)

#### Scenario: 点击股票卡片切换图表
- **WHEN** user clicks a stock card in the watchlist
- **THEN** the K-line chart updates to show that stock's data

### Requirement: 定时刷新

The system SHALL periodically refresh watchlist quotes without user interaction.

#### Scenario: 自动刷新
- **WHEN** page has been open for 30 seconds
- **THEN** watchlist quotes are refreshed from the API and the display updates

#### Scenario: 不影响图表
- **WHEN** watchlist auto-refreshes
- **THEN** the K-line chart is NOT reloaded (only quote board updates)

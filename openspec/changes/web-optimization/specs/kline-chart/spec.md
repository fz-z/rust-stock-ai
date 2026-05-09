## ADDED Requirements

### Requirement: K线数据 API

The system SHALL provide an HTTP endpoint that returns structured K-line (candlestick) data for a given stock code.

#### Scenario: 成功获取K线数据
- **WHEN** client sends `GET /api/klines/600519?days=30`
- **THEN** system returns JSON `{ ok: true, data: { code: "600519", klines: [...] } }` where each kline item contains `date`, `open`, `high`, `low`, `close`, `volume`

#### Scenario: 空股票代码
- **WHEN** client sends `GET /api/klines/` (no code)
- **THEN** system returns 404

#### Scenario: 无效股票代码
- **WHEN** client sends `GET /api/klines/INVALID?days=5` and data provider returns error
- **THEN** system returns `{ ok: false, error: "获取K线失败: ..." }`

#### Scenario: days参数越界
- **WHEN** client sends `GET /api/klines/600519?days=0` or `?days=500`
- **THEN** system clamps days to [1, 365] range and returns data accordingly

### Requirement: 蜡烛图渲染

The system SHALL render a candlestick chart showing K-line data for the specified stock and time range.

#### Scenario: 默认加载30日K线
- **WHEN** page loads with default stock "600519"
- **THEN** chart displays the last 30 trading days as candlesticks with up-red/down-green coloring

#### Scenario: 切换时间范围
- **WHEN** user clicks "60日" button
- **THEN** chart updates to show last 60 trading days without full page reload

#### Scenario: 切换股票代码
- **WHEN** user enters "000001" in the chart stock input and clicks "查看"
- **THEN** chart fetches and displays K-line data for stock 000001

#### Scenario: 鼠标悬停tooltip
- **WHEN** user hovers over a candlestick
- **THEN** tooltip shows date, open, high, low, close, and volume for that day

### Requirement: MA均线叠加

The system SHALL overlay MA5, MA10, and MA20 moving average lines on the candlestick chart.

#### Scenario: MA均线显示
- **WHEN** chart renders with 30+ days of data
- **THEN** three colored lines (MA5 amber, MA10 blue, MA20 purple) are drawn on the main chart area

#### Scenario: 数据不足时不显示MA
- **WHEN** chart renders with fewer than 5 days of data
- **THEN** MA5 line is not drawn for the first 4 data points

### Requirement: 成交量副图

The system SHALL display a volume bar chart below the main candlestick chart, colored by price direction.

#### Scenario: 成交量着色
- **WHEN** a day closes higher than it opened (up day)
- **THEN** volume bar for that day is colored red

#### Scenario: 成交量着色跌
- **WHEN** a day closes lower than or equal to its open (down day)
- **THEN** volume bar for that day is colored green

### Requirement: 图表响应式

The system SHALL resize the chart when the browser window resizes.

#### Scenario: 窗口缩放
- **WHEN** user resizes the browser window
- **THEN** the chart automatically adjusts to fit the new container width

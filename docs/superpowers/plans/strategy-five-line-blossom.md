# 五线开花策略 实现计划

> **Goal:** "五线开花+倚天剑"均线策略：均线粘合→倚天剑突破→回踩确认→买入信号。含完整回测引擎。

**Architecture:** `FiveLineMA` 滚动计算 MA10/30/60/90/120。`analyze()` 扫描全序列识别形态+生成信号。`backtest()` 历史回测输出胜率/收益率/最大回撤。

---

## Task 1: 五线均线 + 形态识别

**File:** `src/strategy.rs`（新建）

- [ ] **Step 1: lib.rs 声明**

```rust
pub mod strategy;
```

- [ ] **Step 2: 创建 strategy.rs — 基础数据结构**

```rust
//! "五线开花 + 倚天剑" 均线策略
use crate::data::KLine;

#[derive(Debug, Clone)]
pub enum Signal {
    Buy { date: String, price: f64, reason: String },
    Sell { date: String, price: f64, reason: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum MaPattern {
    Converging,          // 均线粘合蓄势
    YitianjianBreakout,  // 倚天剑突破
    PullbackConfirm,     // 回踩确认(黄金坑)
    BullishAligned,      // 多头排列
    BearishAligned,      // 空头排列
    None,
}

impl MaPattern {
    pub fn label(&self) -> &str {
        match self {
            MaPattern::Converging => "均线粘合蓄势",
            MaPattern::YitianjianBreakout => "倚天剑突破",
            MaPattern::PullbackConfirm => "回踩确认(黄金坑)",
            MaPattern::BullishAligned => "多头排列",
            MaPattern::BearishAligned => "空头排列",
            MaPattern::None => "无明确形态",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MaBlossomConfig {
    pub convergence_threshold: f64,  // 均线粘合最大间距阈值（默认 1.5%）
    pub pullback_days: usize,        // 回踩观察窗口
    pub volume_shrink_ratio: f64,    // 回踩缩量比例
    pub stop_loss_pct: f64,          // 跌破MA30止损比例（默认 2%）
}

impl Default for MaBlossomConfig {
    fn default() -> Self {
        Self { convergence_threshold: 0.015, pullback_days: 5, volume_shrink_ratio: 1.0, stop_loss_pct: 0.02 }
    }
}

#[derive(Debug, Clone)]
pub struct FiveLineMA {
    pub ma10: f64, pub ma30: f64, pub ma60: f64, pub ma90: f64, pub ma120: f64,
}
```

- [ ] **Step 3: 实现 FiveLineMA 滚动计算**

```rust
fn simple_ma(data: &[f64], period: usize) -> Option<f64> {
    if data.len() < period || period == 0 { return None; }
    Some(data[data.len() - period..].iter().sum::<f64>() / period as f64)
}

impl FiveLineMA {
    /// 从K线序列计算每条K线对应的五线（None 表示数据不足）
    pub fn compute_all(klines: &[KLine]) -> Vec<Option<Self>> {
        let closes: Vec<f64> = klines.iter().map(|k| k.close).collect();
        let mut result = Vec::with_capacity(closes.len());
        for i in 0..closes.len() {
            if i < 9 { result.push(None); continue; }
            let end = i + 1;
            let ma30 = simple_ma(&closes[..end], 30);
            match ma30 {
                Some(v) if v.is_finite() => result.push(Some(FiveLineMA {
                    ma10: simple_ma(&closes[..end], 10).unwrap_or(0.0),
                    ma30: v,
                    ma60: simple_ma(&closes[..end], 60).unwrap_or(0.0),
                    ma90: simple_ma(&closes[..end], 90).unwrap_or(0.0),
                    ma120: simple_ma(&closes[..end], 120).unwrap_or(0.0),
                })),
                _ => result.push(None),
            }
        }
        result
    }

    pub fn valid_count(&self) -> usize {
        [self.ma10, self.ma30, self.ma60, self.ma90, self.ma120].iter().filter(|&&v| v > 0.0).count()
    }

    /// 粘合度（最大间距/最小均线值）
    pub fn spread_ratio(&self) -> f64 {
        let values: Vec<f64> = [self.ma10, self.ma30, self.ma60, self.ma90, self.ma120].into_iter().filter(|&v| v > 0.0).collect();
        if values.len() < 3 { return f64::MAX; }
        let max_ma = values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let min_ma = values.iter().cloned().fold(f64::INFINITY, f64::min);
        if min_ma == 0.0 { f64::MAX } else { (max_ma - min_ma) / min_ma }
    }

    pub fn is_converging(&self, threshold: f64) -> bool { self.spread_ratio() <= threshold }
}
```

- [ ] **Step 4: 编译验证**

```bash
cargo check
```

- [ ] **Step 5: Commit**

```bash
git add -A && git commit -m "feat: add FiveLineMA rolling computation and MaPattern"
```

---

## Task 2: 倚天剑 + 回踩确认 + analyze

**File:** `src/strategy.rs`（追加）

- [ ] **Step 1: 倚天剑检测**

```rust
/// 倚天剑：MA30 金叉上穿其他均线
fn detect_yitianjian(current: &FiveLineMA, prev: &FiveLineMA) -> (bool, Vec<&'static str>) {
    let mut crossed = Vec::new();
    let checks: [(&str, f64, f64); 4] = [
        ("MA10", current.ma10, prev.ma10), ("MA60", current.ma60, prev.ma60),
        ("MA90", current.ma90, prev.ma90), ("MA120", current.ma120, prev.ma120),
    ];
    for (name, cur_ma, prev_ma) in checks {
        if prev_ma > 0.0 && prev.ma30 > 0.0 {
            if prev.ma30 <= prev_ma && current.ma30 > cur_ma { crossed.push(name); }
        }
    }
    (!crossed.is_empty(), crossed)
}
```

- [ ] **Step 2: 回踩确认检测**

```rust
/// 检测回踩：突破后 N 天内缩量回踩 MA30
fn check_pullback(klines: &[KLine], ma_series: &[Option<FiveLineMA>], config: &MaBlossomConfig) -> bool {
    if klines.len() < 5 || ma_series.len() < 5 { return false; }
    let len = klines.len();
    // 回溯找倚天剑突破日
    let mut breakout_idx = None;
    for i in (1..len - 1).rev() {
        let cur = match &ma_series[i] { Some(m) => m, None => continue };
        let prev = match &ma_series[i - 1] { Some(m) => m, None => continue };
        let (is_yj, _) = detect_yitianjian(cur, prev);
        if is_yj { breakout_idx = Some(i); break; }
    }
    let bi = match breakout_idx { Some(i) => i, None => return false };
    let days_since = len - 1 - bi;
    if days_since == 0 || days_since > config.pullback_days { return false; }
    let breakout_vol = klines[bi].volume;
    let current = &klines[len - 1];
    let ma30 = ma_series[len - 1].as_ref().map(|m| m.ma30).unwrap_or(0.0);
    if ma30 == 0.0 { return false; }
    let price_near = (current.close - ma30).abs() / ma30 <= 0.02;
    let vol_shrunk = current.volume < breakout_vol * config.volume_shrink_ratio;
    price_near && vol_shrunk
}
```

- [ ] **Step 3: analyze 主函数**

```rust
#[derive(Debug, Clone)]
pub struct MaBlossomResult {
    pub pattern: MaPattern,
    pub spread_pct: f64,
    pub latest_signal: Option<Signal>,
    pub ma: Option<FiveLineMA>,
    pub alignment_desc: String,
}

pub fn analyze(klines: &[KLine], config: &MaBlossomConfig) -> MaBlossomResult {
    let ma_series = FiveLineMA::compute_all(klines);
    if ma_series.len() < 2 { return MaBlossomResult { pattern: MaPattern::None, spread_pct: 0.0, latest_signal: None, ma: None, alignment_desc: "数据不足".into() }; }
    let current_ma = match ma_series.last().and_then(|m| m.clone()) { Some(m) => m, None => return MaBlossomResult { pattern: MaPattern::None, spread_pct: 0.0, latest_signal: None, ma: None, alignment_desc: "均线数据不足".into() } };
    let spread_pct = current_ma.spread_ratio() * 100.0;
    let is_converging = current_ma.is_converging(config.convergence_threshold);
    let prev_ma = ma_series.iter().rev().skip(1).find_map(|m| m.clone());
    let (yitianjian, crossed_lines) = match prev_ma { Some(ref p) => detect_yitianjian(&current_ma, p), None => (false, vec![]) };
    let is_pullback = check_pullback(klines, &ma_series, config);

    let pattern = if is_pullback { MaPattern::PullbackConfirm }
    else if yitianjian && is_converging { MaPattern::YitianjianBreakout }
    else if yitianjian { MaPattern::YitianjianBreakout }
    else if is_converging { MaPattern::Converging }
    else if current_ma.ma10 > current_ma.ma30 && current_ma.ma30 > current_ma.ma60 && current_ma.ma60 > 0.0 { MaPattern::BullishAligned }
    else if current_ma.ma10 < current_ma.ma30 && current_ma.ma30 < current_ma.ma60 && current_ma.ma60 > 0.0 { MaPattern::BearishAligned }
    else { MaPattern::None };

    let last_close = klines.last().map(|k| k.close).unwrap_or(0.0);
    let latest_signal = if pattern == MaPattern::PullbackConfirm {
        Some(Signal::Buy { date: klines.last().map(|k| k.date.clone()).unwrap_or_default(), price: last_close,
            reason: if is_converging { "均线粘合+倚天剑突破后缩量回踩MA30，黄金坑买点".into() }
            else { format!("倚天剑突破后回踩确认，穿越均线: {}", crossed_lines.join(", ")) } })
    } else if yitianjian && is_converging {
        Some(Signal::Buy { date: klines.last().map(|k| k.date.clone()).unwrap_or_default(), price: last_close,
            reason: format!("倚天剑突破！MA30金叉上穿: {}，均线粘合度 {:.1}%", crossed_lines.join(", "), spread_pct) })
    } else if last_close < current_ma.ma30 * (1.0 - config.stop_loss_pct) && current_ma.ma30 > 0.0 {
        Some(Signal::Sell { date: klines.last().map(|k| k.date.clone()).unwrap_or_default(), price: last_close,
            reason: format!("跌破MA30({:.2})止损，跌幅超出{:.1}%", current_ma.ma30, config.stop_loss_pct * 100.0) })
    } else { None };

    let alignment_desc = if yitianjian { format!("倚天剑形态：MA30({:.2}) 金叉上穿 [{}]", current_ma.ma30, crossed_lines.join(", ")) }
    else { format!("MA10:{:.2} MA30:{:.2} MA60:{:.2} MA90:{:.2} MA120:{:.2} | 粘合度:{:.1}%", current_ma.ma10, current_ma.ma30, current_ma.ma60, current_ma.ma90, current_ma.ma120, spread_pct) };

    MaBlossomResult { pattern, spread_pct, latest_signal, ma: Some(current_ma), alignment_desc }
}
```

- [ ] **Step 4: 编译 + 单元测试**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    fn make_kline(date: &str, close: f64, volume: f64) -> KLine {
        KLine { code: "TEST".into(), date: date.into(), open: close*0.99, high: close*1.02, low: close*0.98, close, volume, amount: None }
    }
    #[test]
    fn test_convergence_detection() {
        let closes: Vec<f64> = (0..150).map(|_| 10.0).collect();
        let klines: Vec<KLine> = closes.iter().enumerate().map(|(i,&c)| make_kline(&format!("2024-{:02}-{:02}", 1+i/30, 1+i%28), c, 1e6)).collect();
        let result = analyze(&klines, &MaBlossomConfig::default());
        assert!(result.spread_pct < 1.5);
    }
    #[test]
    fn test_no_false_signal_on_trend() {
        let klines: Vec<KLine> = (0..150).map(|i| make_kline(&format!("2024-{:02}-{:02}", 1+i/30, 1+i%28), 10.0 + i as f64 * 0.5, 1e6)).collect();
        let result = analyze(&klines, &MaBlossomConfig::default());
        assert!(result.pattern == MaPattern::BullishAligned || result.pattern == MaPattern::None);
    }
}
```

```bash
cargo test strategy
```

Expected: 2 tests PASS.

- [ ] **Step 5: Commit**

```bash
git add -A && git commit -m "feat: add yitianjian breakout detection and analyze()"
```

---

## Task 3: 回测引擎 + 格式化输出

**File:** `src/strategy.rs`（追加）

- [ ] **Step 1: 回测数据结构**

```rust
#[derive(Debug, Clone)]
pub struct BacktestTrade {
    pub buy_date: String, pub buy_price: f64, pub sell_date: String, pub sell_price: f64,
    pub profit_pct: f64, pub hold_days: usize,
}

pub struct BacktestResult {
    pub trades: Vec<BacktestTrade>,
    pub total_return_pct: f64,
    pub win_rate: f64,
    pub max_drawdown_pct: f64,
    pub initial_capital: f64,
    pub final_capital: f64,
}
```

- [ ] **Step 2: backtest() 实现**

```rust
pub fn backtest(klines: &[KLine], config: &MaBlossomConfig, initial_capital: f64) -> BacktestResult {
    let ma_series = FiveLineMA::compute_all(klines);
    let mut trades = Vec::new();
    let mut position: Option<BacktestTrade> = None;
    let mut i = 120; // 从第120天开始（均线数据充足）
    while i < klines.len() {
        let cur = match &ma_series[i] { Some(m) => m, None => { i+=1; continue; } };
        let prev = match &ma_series[i - 1] { Some(m) => m, None => { i+=1; continue; } };
        let is_conv = cur.is_converging(config.convergence_threshold);
        let (is_yj, _) = detect_yitianjian(cur, prev);
        // 买入条件：均线粘合 + 倚天剑
        if position.is_none() && is_conv && is_yj {
            position = Some(BacktestTrade { buy_date: klines[i].date.clone(), buy_price: klines[i].close, sell_date: String::new(), sell_price: 0.0, profit_pct: 0.0, hold_days: 0 });
            i += 1; continue;
        }
        // 卖出条件：跌破 MA30 止损
        if let Some(ref mut trade) = position {
            if klines[i].close < cur.ma30 * (1.0 - config.stop_loss_pct) {
                trade.sell_date = klines[i].date.clone();
                trade.sell_price = klines[i].close;
                trade.profit_pct = (klines[i].close - trade.buy_price) / trade.buy_price * 100.0;
                trade.hold_days = klines.iter().position(|k| k.date == trade.buy_date).map(|p| i - p).unwrap_or(0);
                trades.push(trade.clone());
                position = None;
            }
        }
        i += 1;
    }
    let win_count = trades.iter().filter(|t| t.profit_pct > 0.0).count();
    let win_rate = if trades.is_empty() { 0.0 } else { win_count as f64 / trades.len() as f64 * 100.0 };
    let total_return = trades.iter().map(|t| t.profit_pct).sum::<f64>();
    let max_dd = trades.iter().map(|t| t.profit_pct).fold(0.0f64, |a, b| a.min(b)).abs();
    BacktestResult { trades, total_return_pct: total_return, win_rate, max_drawdown_pct: max_dd, initial_capital, final_capital: initial_capital * (1.0 + total_return / 100.0) }
}
```

- [ ] **Step 3: format_strategy_summary**

```rust
pub fn format_strategy_summary(result: &MaBlossomResult) -> String {
    let mut lines = vec![
        "## 五线开花策略信号".to_string(),
        format!("- 均线形态: **{}**", result.pattern.label()),
        format!("- 均线粘合度: **{:.1}%**", result.spread_pct),
    ];
    if let Some(ref ma) = result.ma {
        lines.push(format!("- 五线位置: MA10={:.2} MA30={:.2} MA60={:.2} MA90={:.2} MA120={:.2}", ma.ma10, ma.ma30, ma.ma60, ma.ma90, ma.ma120));
    }
    lines.push(format!("- 排列状态: {}", result.alignment_desc));
    if let Some(ref signal) = result.latest_signal {
        match signal {
            Signal::Buy { price, reason, .. } => lines.push(format!("- ⚠️ **买入信号**: 价格 {:.2}, 原因: {}", price, reason)),
            Signal::Sell { price, reason, .. } => lines.push(format!("- ⚠️ **卖出信号**: 价格 {:.2}, 原因: {}", price, reason)),
        }
    }
    lines.push(String::new());
    lines.join("\n")
}
```

- [ ] **Step 4: 编译 + 全部测试**

```bash
cargo test strategy
cargo check
```

- [ ] **Step 5: 更新 lib.rs 导出**

```rust
pub use strategy::{MaBlossomConfig, MaBlossomResult, Signal, MaPattern, FiveLineMA, analyze, backtest, format_strategy_summary};
```

- [ ] **Step 6: Commit**

```bash
git add -A && git commit -m "feat: add backtest engine and strategy summary formatting"
```

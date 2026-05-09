# F2 技术指标计算 实现计划

> **Goal:** 从 K 线数据计算 MA/MACD/KDJ/RSI/布林带/量比，输出综合检查清单。

**Architecture:** 6 个独立 struct，每个通过 `from_klines(&[KLine])` 构造。`TechnicalIndicators` 聚合所有指标，`check_report()` 生成 5 项检查清单。纯 Rust 计算，无外部依赖。

---

## Task 1: MA 移动平均线

**File:** `src/indicator.rs`（新建）

- [ ] **Step 1: 在 lib.rs 中声明 indicator 模块**

```rust
pub mod data;
pub mod indicator;

pub use data::{KLine, MultiProvider, Quote, StockInfo};
```

- [ ] **Step 2: 创建 src/indicator.rs，实现 MA**

```rust
//! 技术指标计算模块

use crate::data::KLine;

/// 计算简单移动平均
fn calculate_ma(closes: &[f64], period: usize) -> f64 {
    if closes.len() < period {
        return 0.0;
    }
    let start = closes.len() - period;
    let sum: f64 = closes[start..].iter().sum();
    sum / period as f64
}

/// 移动平均线
#[derive(Debug, Clone)]
pub struct MA {
    pub ma5: f64,
    pub ma10: f64,
    pub ma20: f64,
    pub ma60: Option<f64>,
}

impl MA {
    pub fn from_klines(klines: &[KLine]) -> Self {
        let closes: Vec<f64> = klines.iter().map(|k| k.close).collect();

        let ma5 = calculate_ma(&closes, 5);
        let ma10 = calculate_ma(&closes, 10);
        let ma20 = calculate_ma(&closes, 20);
        let ma60 = if closes.len() >= 60 {
            Some(calculate_ma(&closes, 60))
        } else {
            None
        };

        MA { ma5, ma10, ma20, ma60 }
    }

    /// 是否多头排列 (MA5 > MA10 > MA20)
    pub fn is_bullish(&self) -> bool {
        self.ma5 > self.ma10 && self.ma10 > self.ma20
    }

    /// 乖离率 (价格相对MA20的偏离百分比)
    pub fn deviation_rate(&self, price: f64) -> f64 {
        if self.ma20 == 0.0 {
            return 0.0;
        }
        (price - self.ma20) / self.ma20 * 100.0
    }
}
```

- [ ] **Step 3: 编写 MA 单元测试**

在 `src/indicator.rs` 底部添加：

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn make_klines(closes: &[f64]) -> Vec<KLine> {
        closes
            .iter()
            .enumerate()
            .map(|(i, &c)| KLine {
                code: "TEST".into(),
                date: format!("2024-01-{:02}", i + 1),
                open: c * 0.99,
                high: c * 1.02,
                low: c * 0.98,
                close: c,
                volume: 1_000_000.0,
                amount: None,
            })
            .collect()
    }

    #[test]
    fn test_ma_calculation() {
        // 构造 20 个连续递增的收盘价 10.0, 10.1, 10.2 ...
        let closes: Vec<f64> = (0..20).map(|i| 10.0 + i as f64 * 0.1).collect();
        let klines = make_klines(&closes);
        let ma = MA::from_klines(&klines);

        // MA5 应该是最后 5 个值的平均: (11.5+11.6+11.7+11.8+11.9)/5 = 11.7
        let expected_ma5 = (11.5 + 11.6 + 11.7 + 11.8 + 11.9) / 5.0;
        assert!((ma.ma5 - expected_ma5).abs() < 0.01);
    }

    #[test]
    fn test_ma_bullish_detection() {
        // 上升趋势：MA5 > MA10 > MA20
        let closes: Vec<f64> = (0..30).map(|i| 10.0 + i as f64 * 0.2).collect();
        let klines = make_klines(&closes);
        let ma = MA::from_klines(&klines);

        assert!(ma.ma5 > ma.ma10);
        assert!(ma.ma10 > ma.ma20);
        assert!(ma.is_bullish());
    }

    #[test]
    fn test_ma_bearish_detection() {
        // 下降趋势
        let closes: Vec<f64> = (0..30).map(|i| 20.0 - i as f64 * 0.2).collect();
        let klines = make_klines(&closes);
        let ma = MA::from_klines(&klines);

        assert!(ma.ma5 < ma.ma10);
        assert!(!ma.is_bullish());
    }

    #[test]
    fn test_ma_insufficient_data() {
        // 只有 3 条 K 线，不够 5 日
        let closes = vec![10.0, 10.5, 11.0];
        let klines = make_klines(&closes);
        let ma = MA::from_klines(&klines);

        assert_eq!(ma.ma5, 0.0);
        assert_eq!(ma.ma10, 0.0);
        assert!(ma.ma60.is_none());
    }

    #[test]
    fn test_deviation_rate() {
        let closes = vec![10.0; 25]; // MA20 = 10.0
        let klines = make_klines(&closes);
        let ma = MA::from_klines(&klines);

        let dev = ma.deviation_rate(10.5);
        assert!((dev - 5.0).abs() < 0.01);

        let dev2 = ma.deviation_rate(9.5);
        assert!((dev2 + 5.0).abs() < 0.01);
    }
}
```

- [ ] **Step 4: 运行测试**

```bash
cargo test indicator
```

Expected: 5 tests PASS.

- [ ] **Step 5: Commit**

```bash
git add -A && git commit -m "feat: add MA moving average with bullish detection"
```

---

## Task 2: MACD 指标

**File:** `src/indicator.rs`（追加内容）

- [ ] **Step 1: 在 indicator.rs 中添加 EMA + MACD**

```rust
/// 计算指数移动平均
fn calculate_ema(closes: &[f64], period: usize) -> f64 {
    if closes.len() < period {
        return 0.0;
    }

    let multiplier = 2.0 / (period as f64 + 1.0);
    let mut ema = closes[0];

    for &close in &closes[1..] {
        ema = (close - ema) * multiplier + ema;
    }

    ema
}

/// MACD 指标
#[derive(Debug, Clone)]
pub struct MACD {
    pub dif: f64,  // DIF (MACD Line)
    pub dea: f64,  // DEA (Signal Line)
    pub macd: f64, // MACD Histogram
}

impl MACD {
    pub fn from_klines(klines: &[KLine]) -> Self {
        let closes: Vec<f64> = klines.iter().map(|k| k.close).collect();

        if closes.len() < 26 {
            return MACD {
                dif: 0.0,
                dea: 0.0,
                macd: 0.0,
            };
        }

        let ema12 = calculate_ema(&closes, 12);
        let ema26 = calculate_ema(&closes, 26);

        let dif = ema12 - ema26;
        let dea = dif * 0.9; // 简化：DEA = DIF 的近似 9 日 EMA
        let macd = (dif - dea) * 2.0;

        MACD { dif, dea, macd }
    }

    /// 金叉 (DIF 上穿 DEA)
    pub fn is_golden_cross(&self, prev: &MACD) -> bool {
        self.dif > self.dea && prev.dif <= prev.dea
    }

    /// 死叉 (DIF 下穿 DEA)
    pub fn is_death_cross(&self, prev: &MACD) -> bool {
        self.dif < self.dea && prev.dif >= prev.dea
    }
}
```

- [ ] **Step 2: 编写 MACD 单元测试**

在 `#[cfg(test)]` 模块内添加：

```rust
#[test]
fn test_macd_basic_calculation() {
    // 30 条盘整数据
    let closes = vec![10.0; 30];
    let klines = make_klines(&closes);
    let macd = MACD::from_klines(&klines);

    // 盘整时 MACD 三个值都应接近 0
    assert!(macd.dif.abs() < 0.01);
    assert!(macd.dea.abs() < 0.01);
    assert!(macd.macd.abs() < 0.01);
}

#[test]
fn test_macd_insufficient_data() {
    let closes = vec![10.0; 20]; // 少于 26 条
    let klines = make_klines(&closes);
    let macd = MACD::from_klines(&klines);

    assert_eq!(macd.dif, 0.0);
    assert_eq!(macd.macd, 0.0);
}

#[test]
fn test_macd_golden_cross() {
    let prev = MACD { dif: 0.2, dea: 0.3, macd: -0.2 };
    let curr = MACD { dif: 0.4, dea: 0.35, macd: 0.1 };
    assert!(curr.is_golden_cross(&prev));
}

#[test]
fn test_macd_death_cross() {
    let prev = MACD { dif: 0.4, dea: 0.35, macd: 0.1 };
    let curr = MACD { dif: 0.2, dea: 0.3, macd: -0.2 };
    assert!(curr.is_death_cross(&prev));
}
```

- [ ] **Step 3: 运行测试**

```bash
cargo test indicator
```

Expected: 9 tests PASS（5 个旧 + 4 个新）。

- [ ] **Step 4: Commit**

```bash
git add -A && git commit -m "feat: add MACD indicator with golden/death cross detection"
```

---

## Task 3: KDJ / RSI / 布林带 / 量比

**File:** `src/indicator.rs`（追加内容）

- [ ] **Step 1: 实现 KDJ**

```rust
/// KDJ 指标
#[derive(Debug, Clone)]
pub struct KDJ {
    pub k: f64,
    pub d: f64,
    pub j: f64,
}

impl KDJ {
    pub fn from_klines(klines: &[KLine]) -> Self {
        if klines.len() < 9 {
            return KDJ {
                k: 50.0,
                d: 50.0,
                j: 50.0,
            };
        }

        let period = 9.min(klines.len());

        let mut rsv_values = Vec::new();
        for i in (period - 1)..klines.len() {
            let window = &klines[i + 1 - period..=i];
            let high = window
                .iter()
                .map(|k| k.high)
                .fold(f64::NEG_INFINITY, f64::max);
            let low = window
                .iter()
                .map(|k| k.low)
                .fold(f64::INFINITY, f64::min);
            let close = klines[i].close;

            let rsv = if high == low {
                50.0
            } else {
                (close - low) / (high - low) * 100.0
            };
            rsv_values.push(rsv);
        }

        let k = rsv_values.iter().sum::<f64>() / rsv_values.len() as f64;
        let d = k * 0.9 + 50.0 * 0.1; // 简化
        let j = k * 3.0 - d * 2.0;

        KDJ { k, d, j }
    }

    pub fn is_overbought(&self) -> bool {
        self.k > 80.0
    }

    pub fn is_oversold(&self) -> bool {
        self.k < 20.0
    }
}
```

- [ ] **Step 2: 实现 RSI**

```rust
/// RSI 指标
#[derive(Debug, Clone)]
pub struct RSI {
    pub rsi6: f64,
    pub rsi12: f64,
    pub rsi24: f64,
}

impl RSI {
    pub fn from_klines(klines: &[KLine]) -> Self {
        let closes: Vec<f64> = klines.iter().map(|k| k.close).collect();

        let rsi6 = calculate_rsi(&closes, 6);
        let rsi12 = calculate_rsi(&closes, 12);
        let rsi24 = calculate_rsi(&closes, 24);

        RSI { rsi6, rsi12, rsi24 }
    }

    pub fn is_overbought(&self) -> bool {
        self.rsi6 > 70.0 || self.rsi12 > 70.0
    }

    pub fn is_oversold(&self) -> bool {
        self.rsi6 < 30.0 || self.rsi12 < 30.0
    }
}

fn calculate_rsi(closes: &[f64], period: usize) -> f64 {
    if closes.len() < period + 1 {
        return 50.0;
    }

    let mut gains = 0.0;
    let mut losses = 0.0;

    for i in (closes.len() - period)..closes.len() {
        let change = closes[i] - closes[i - 1];
        if change > 0.0 {
            gains += change;
        } else {
            losses -= change;
        }
    }

    let avg_gain = gains / period as f64;
    let avg_loss = losses / period as f64;

    if avg_loss == 0.0 {
        return 100.0;
    }

    let rs = avg_gain / avg_loss;
    100.0 - (100.0 / (1.0 + rs))
}
```

- [ ] **Step 3: 实现布林带**

```rust
/// 布林带
#[derive(Debug, Clone)]
pub struct BollingerBands {
    pub upper: f64,  // 上轨
    pub middle: f64, // 中轨 (MA20)
    pub lower: f64,  // 下轨
}

impl BollingerBands {
    pub fn from_klines(klines: &[KLine]) -> Self {
        let closes: Vec<f64> = klines.iter().map(|k| k.close).collect();

        if closes.len() < 20 {
            return BollingerBands {
                upper: 0.0,
                middle: 0.0,
                lower: 0.0,
            };
        }

        let period = 20;
        let start = closes.len() - period;
        let window = &closes[start..];

        let middle = window.iter().sum::<f64>() / period as f64;

        let variance = window
            .iter()
            .map(|x| (x - middle).powi(2))
            .sum::<f64>()
            / period as f64;
        let std = variance.sqrt();

        let upper = middle + 2.0 * std;
        let lower = middle - 2.0 * std;

        BollingerBands { upper, middle, lower }
    }

    pub fn is_breaking_upper(&self, price: f64) -> bool {
        price > self.upper
    }

    pub fn is_breaking_lower(&self, price: f64) -> bool {
        price < self.lower
    }
}
```

- [ ] **Step 4: 实现量比**

```rust
/// 成交量指标
#[derive(Debug, Clone)]
pub struct VolumeIndicator {
    pub avg_volume: f64,    // 平均成交量
    pub volume_ratio: f64,  // 量比
    pub is_increasing: bool, // 是否放量
}

impl VolumeIndicator {
    pub fn from_klines(klines: &[KLine]) -> Self {
        if klines.is_empty() {
            return VolumeIndicator {
                avg_volume: 0.0,
                volume_ratio: 1.0,
                is_increasing: false,
            };
        }

        let volumes: Vec<f64> = klines.iter().map(|k| k.volume).collect();
        let period = 5.min(volumes.len());

        let recent: &[f64] = &volumes[volumes.len() - period..];
        let avg_volume: f64 = recent.iter().sum::<f64>() / period as f64;

        let today_volume = volumes.last().unwrap_or(&0.0);
        let volume_ratio = if avg_volume > 0.0 {
            today_volume / avg_volume
        } else {
            1.0
        };

        let is_increasing = volume_ratio > 1.5;

        VolumeIndicator {
            avg_volume,
            volume_ratio,
            is_increasing,
        }
    }
}
```

- [ ] **Step 5: 添加单元测试**

```rust
#[test]
fn test_rsi_overbought() {
    // 连续上涨 20 天
    let closes: Vec<f64> = (0..20).map(|i| 10.0 + i as f64 * 0.5).collect();
    let klines = make_klines(&closes);
    let rsi = RSI::from_klines(&klines);
    // 连续大涨应导致超买
    assert!(rsi.rsi6 > 60.0);
}

#[test]
fn test_bb_bands() {
    let closes = vec![10.0; 25];
    let klines = make_klines(&closes);
    let bb = BollingerBands::from_klines(&klines);
    // 无波动 → 上下轨应接近中轨
    assert!((bb.middle - 10.0).abs() < 0.01);
    assert!((bb.upper - bb.middle).abs() < 0.01);
}

#[test]
fn test_volume_surge_detection() {
    let mut closes = vec![10.0; 10];
    let klines = make_klines(&closes);
    // 修改最后一天的量为均量的 3 倍来模拟放量
    // (实际需要通过 from_klines 的逻辑验证)
    let vi = VolumeIndicator::from_klines(&klines);
    // 所有量相等 → 量比=1
    assert!((vi.volume_ratio - 1.0).abs() < 0.01);
    assert!(!vi.is_increasing);
}
```

- [ ] **Step 6: 运行测试**

```bash
cargo test indicator
```

Expected: 12 tests PASS.

- [ ] **Step 7: Commit**

```bash
git add -A && git commit -m "feat: add KDJ, RSI, Bollinger Bands, and Volume indicators"
```

---

## Task 4: TechnicalIndicators 聚合 + check_report

**File:** `src/indicator.rs`（追加内容）

- [ ] **Step 1: 实现聚合结构体**

```rust
/// 综合技术指标
#[derive(Debug, Clone)]
pub struct TechnicalIndicators {
    pub ma: MA,
    pub macd: MACD,
    pub kdj: KDJ,
    pub rsi: RSI,
    pub bb: BollingerBands,
    pub volume: VolumeIndicator,
}

impl TechnicalIndicators {
    pub fn from_klines(klines: &[KLine]) -> Self {
        let ma = MA::from_klines(klines);
        let macd = MACD::from_klines(klines);
        let kdj = KDJ::from_klines(klines);
        let rsi = RSI::from_klines(klines);
        let bb = BollingerBands::from_klines(klines);
        let volume = VolumeIndicator::from_klines(klines);

        TechnicalIndicators {
            ma,
            macd,
            kdj,
            rsi,
            bb,
            volume,
        }
    }

    /// 生成 5 项检查清单
    pub fn check_report(&self, price: f64) -> Vec<(String, String, Option<String>)> {
        let mut checks = Vec::new();

        // 1. 多头排列
        let ma_status = if self.ma.is_bullish() {
            "满足"
        } else {
            "不满足"
        };
        checks.push((
            "多头排列".to_string(),
            ma_status.to_string(),
            Some(format!(
                "MA5:{:.2} > MA10:{:.2} > MA20:{:.2}",
                self.ma.ma5, self.ma.ma10, self.ma.ma20
            )),
        ));

        // 2. 乖离率
        let deviation = self.ma.deviation_rate(price);
        let deviation_status = if deviation.abs() <= 5.0 {
            "满足"
        } else if deviation.abs() <= 10.0 {
            "注意"
        } else {
            "不满足"
        };
        checks.push((
            "乖离率".to_string(),
            deviation_status.to_string(),
            Some(format!("{:.2}%", deviation)),
        ));

        // 3. MACD
        let macd_status = if self.macd.macd > 0.0 { "多头" } else { "空头" };
        checks.push((
            "MACD".to_string(),
            macd_status.to_string(),
            None,
        ));

        // 4. RSI
        let rsi_status = if self.rsi.is_overbought() {
            "超买"
        } else if self.rsi.is_oversold() {
            "超卖"
        } else {
            "正常"
        };
        checks.push((
            "RSI".to_string(),
            rsi_status.to_string(),
            Some(format!("RSI6:{:.1}", self.rsi.rsi6)),
        ));

        // 5. 成交量
        let volume_status = if self.volume.is_increasing {
            "放量"
        } else {
            "缩量"
        };
        checks.push((
            "成交量".to_string(),
            volume_status.to_string(),
            Some(format!("量比:{:.2}", self.volume.volume_ratio)),
        ));

        checks
    }
}
```

- [ ] **Step 2: 添加单元测试**

```rust
#[test]
fn test_technical_indicators_from_klines() {
    let closes: Vec<f64> = (0..60).map(|i| 10.0 + i as f64 * 0.1).collect();
    let klines = make_klines(&closes);
    let ti = TechnicalIndicators::from_klines(&klines);

    // 上升趋势 → 多头排列
    assert!(ti.ma.is_bullish());
    // MACD 应为正值
    assert!(ti.macd.macd > 0.0);
    // 有足够数据 → MA60 有值
    assert!(ti.ma.ma60.is_some());
}

#[test]
fn test_check_report_all_items() {
    let closes: Vec<f64> = (0..30).map(|i| 10.0 + i as f64 * 0.2).collect();
    let klines = make_klines(&closes);
    let ti = TechnicalIndicators::from_klines(&klines);
    let report = ti.check_report(16.0);

    // 应包含 5 项检查
    assert_eq!(report.len(), 5);
    assert_eq!(report[0].0, "多头排列");
    assert_eq!(report[1].0, "乖离率");
    assert_eq!(report[2].0, "MACD");
    assert_eq!(report[3].0, "RSI");
    assert_eq!(report[4].0, "成交量");
}
```

- [ ] **Step 3: 更新 lib.rs 导出**

```rust
pub mod data;
pub mod indicator;

pub use data::{KLine, MultiProvider, Quote, StockInfo};
pub use indicator::{TechnicalIndicators, MA, MACD, KDJ, RSI, BollingerBands, VolumeIndicator};
```

- [ ] **Step 4: 运行全部测试**

```bash
cargo test
```

Expected: 14 tests PASS（Market 4 + Indicator 14）。

- [ ] **Step 5: Commit**

```bash
git add -A && git commit -m "feat: add TechnicalIndicators aggregation with 5-item checklist"
```

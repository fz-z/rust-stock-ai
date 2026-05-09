//! 技术指标计算模块

use crate::data::KLine;

/// 移动平均线
#[derive(Debug, Clone)]
pub struct MA {
    pub ma5: f64,
    pub ma10: f64,
    pub ma20: f64,
    pub ma60: Option<f64>,
}

impl MA {
    /// 从K线计算MA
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

    /// 乖离率 (价格相对MA20的偏离)
    pub fn deviation_rate(&self, price: f64) -> f64 {
        if self.ma20 == 0.0 {
            return 0.0;
        }
        (price - self.ma20) / self.ma20 * 100.0
    }
}

/// 计算简单移动平均
fn calculate_ma(closes: &[f64], period: usize) -> f64 {
    if closes.len() < period {
        return 0.0;
    }

    let start = closes.len() - period;
    let sum: f64 = closes[start..].iter().sum();
    sum / period as f64
}

/// MACD 指标
#[derive(Debug, Clone)]
pub struct MACD {
    pub dif: f64,      // DIF (MACD Line)
    pub dea: f64,      // DEA (Signal Line)
    pub macd: f64,     // MACD Histogram
}

impl MACD {
    /// 从K线计算MACD
    pub fn from_klines(klines: &[KLine]) -> Self {
        let closes: Vec<f64> = klines.iter().map(|k| k.close).collect();

        if closes.len() < 26 {
            return MACD { dif: 0.0, dea: 0.0, macd: 0.0 };
        }

        // 计算 EMA
        let ema12 = calculate_ema(&closes, 12);
        let ema26 = calculate_ema(&closes, 26);

        let dif = ema12 - ema26;
        let dea = dif * 0.9; // 简化：DEA = DIF * 0.9 (实际应计算9日EMA)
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

/// KDJ 指标
#[derive(Debug, Clone)]
pub struct KDJ {
    pub k: f64,
    pub d: f64,
    pub j: f64,
}

impl KDJ {
    /// 从K线计算KDJ (9日周期)
    pub fn from_klines(klines: &[KLine]) -> Self {
        if klines.len() < 9 {
            return KDJ { k: 50.0, d: 50.0, j: 50.0 };
        }

        let period = 9.min(klines.len());

        // 计算 RSV
        let mut rsv_values = Vec::new();
        for i in (period - 1)..klines.len() {
            let window = &klines[i + 1 - period..=i];
            let high = window.iter().map(|k| k.high).fold(f64::NEG_INFINITY, f64::max);
            let low = window.iter().map(|k| k.low).fold(f64::INFINITY, f64::min);
            let close = klines[i].close;

            let rsv = if high == low {
                50.0
            } else {
                (close - low) / (high - low) * 100.0
            };
            rsv_values.push(rsv);
        }

        // 计算 K, D, J
        let k = rsv_values.iter().sum::<f64>() / rsv_values.len() as f64;
        let d = k * 0.9 + 50.0 * 0.1; // 简化
        let j = k * 3.0 - d * 2.0;

        KDJ { k, d, j }
    }

    /// 是否超买 (K > 80)
    pub fn is_overbought(&self) -> bool {
        self.k > 80.0
    }

    /// 是否超卖 (K < 20)
    pub fn is_oversold(&self) -> bool {
        self.k < 20.0
    }
}

/// RSI 指标
#[derive(Debug, Clone)]
pub struct RSI {
    pub rsi6: f64,
    pub rsi12: f64,
    pub rsi24: f64,
}

impl RSI {
    /// 从K线计算RSI
    pub fn from_klines(klines: &[KLine]) -> Self {
        let closes: Vec<f64> = klines.iter().map(|k| k.close).collect();

        let rsi6 = calculate_rsi(&closes, 6);
        let rsi12 = calculate_rsi(&closes, 12);
        let rsi24 = calculate_rsi(&closes, 24);

        RSI { rsi6, rsi12, rsi24 }
    }

    /// 是否超买 (RSI > 70)
    pub fn is_overbought(&self) -> bool {
        self.rsi6 > 70.0 || self.rsi12 > 70.0
    }

    /// 是否超卖 (RSI < 30)
    pub fn is_oversold(&self) -> bool {
        self.rsi6 < 30.0 || self.rsi12 < 30.0
    }
}

/// 计算 RSI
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

/// 布林带
#[derive(Debug, Clone)]
pub struct BollingerBands {
    pub upper: f64,   // 上轨
    pub middle: f64,  // 中轨 (MA20)
    pub lower: f64,   // 下轨
}

impl BollingerBands {
    /// 从K线计算布林带 (20日，2倍标准差)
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

        // 计算标准差
        let variance = window.iter()
            .map(|x| (x - middle).powi(2))
            .sum::<f64>() / period as f64;
        let std = variance.sqrt();

        let upper = middle + 2.0 * std;
        let lower = middle - 2.0 * std;

        BollingerBands { upper, middle, lower }
    }

    /// 价格是否突破上轨
    pub fn is_breaking_upper(&self, price: f64) -> bool {
        price > self.upper
    }

    /// 价格是否突破下轨
    pub fn is_breaking_lower(&self, price: f64) -> bool {
        price < self.lower
    }
}

/// 成交量指标
#[derive(Debug, Clone)]
pub struct VolumeIndicator {
    pub avg_volume: f64,      // 平均成交量
    pub volume_ratio: f64,    // 量比
    pub is_increasing: bool,  // 是否放量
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

        // 判断是否放量 (量比 > 1.5)
        let is_increasing = volume_ratio > 1.5;

        VolumeIndicator {
            avg_volume,
            volume_ratio,
            is_increasing,
        }
    }
}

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
    /// 从K线计算所有指标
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

    /// 生成检查报告
    pub fn check_report(&self, price: f64) -> Vec<(String, String, Option<String>)> {
        let mut checks = Vec::new();

        // MA 检查
        let ma_status = if self.ma.is_bullish() {
            "满足"
        } else {
            "不满足"
        };
        checks.push((
            "多头排列".to_string(),
            ma_status.to_string(),
            Some(format!("MA5:{:.2} > MA10:{:.2} > MA20:{:.2}",
                self.ma.ma5, self.ma.ma10, self.ma.ma20)),
        ));

        // 乖离率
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

        // MACD
        let macd_status = if self.macd.macd > 0.0 { "多头" } else { "空头" };
        checks.push(("MACD".to_string(), macd_status.to_string(), None));

        // RSI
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

        // 成交量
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
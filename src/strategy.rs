//! "五线开花 + 倚天剑" 均线策略模块
//!
//! 策略核心三信号：
//! 1. 均线粘合：MA10/30/60/90/120 在低位紧密贴合（间距 < 阈值）
//! 2. 倚天剑：MA30 金叉上穿所有粘合均线，形成突破
//! 3. 回踩确认：突破后缩量回踩 MA30 支撑 → 买点
//!
//! 卖出：跌破 MA30 止损

use crate::data::KLine;

/// 策略信号
#[derive(Debug, Clone)]
pub enum Signal {
    /// 买入信号（日期, 价格, 原因）
    Buy { date: String, price: f64, reason: String },
    /// 卖出信号（日期, 价格, 原因）
    Sell { date: String, price: f64, reason: String },
}

/// 当前均线形态
#[derive(Debug, Clone, PartialEq)]
pub enum MaPattern {
    /// 均线粘合中（蓄势）
    Converging,
    /// 倚天剑突破（MA30 金叉上穿）
    YitianjianBreakout,
    /// 回踩确认中（黄金坑买点）
    PullbackConfirm,
    /// 多头排列（趋势确立）
    BullishAligned,
    /// 空头排列
    BearishAligned,
    /// 无明显形态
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

/// 策略配置
#[derive(Debug, Clone)]
pub struct MaBlossomConfig {
    /// 均线粘合最大间距阈值（默认 1.5%）
    pub convergence_threshold: f64,
    /// 回踩观察窗口天数（默认 5）
    pub pullback_days: usize,
    /// 回踩时成交量需低于突破日的比例
    pub volume_shrink_ratio: f64,
    /// 跌破 MA30 的止损比例（默认 2%）
    pub stop_loss_pct: f64,
}

impl Default for MaBlossomConfig {
    fn default() -> Self {
        Self {
            convergence_threshold: 0.015,
            pullback_days: 5,
            volume_shrink_ratio: 1.0,
            stop_loss_pct: 0.02,
        }
    }
}

/// 五线开花均线数据
#[derive(Debug, Clone)]
pub struct FiveLineMA {
    pub ma10: f64,
    pub ma30: f64,
    pub ma60: f64,
    pub ma90: f64,
    pub ma120: f64,
}

impl FiveLineMA {
    /// 从 K 线序列计算五条均线（基于截至每条 K 线的滚动值）
    pub fn compute_all(klines: &[KLine]) -> Vec<Option<Self>> {
        let closes: Vec<f64> = klines.iter().map(|k| k.close).collect();
        let mut result = Vec::with_capacity(closes.len());

        for i in 0..closes.len() {
            if i < 9 {
                result.push(None);
                continue;
            }
            let end = i + 1;
            let ma10 = simple_ma(&closes[..end], 10);
            let ma30 = simple_ma(&closes[..end], 30);
            let ma60 = simple_ma(&closes[..end], 60);
            let ma90 = simple_ma(&closes[..end], 90);
            let ma120 = simple_ma(&closes[..end], 120);

            match ma30 {
                Some(ma30_val) if ma30_val.is_finite() => {
                    result.push(Some(FiveLineMA {
                        ma10: ma10.unwrap_or(0.0),
                        ma30: ma30_val,
                        ma60: ma60.unwrap_or(0.0),
                        ma90: ma90.unwrap_or(0.0),
                        ma120: ma120.unwrap_or(0.0),
                    }));
                }
                _ => result.push(None),
            }
        }
        result
    }

    /// 五条均线有效数量（非零）
    pub fn valid_count(&self) -> usize {
        [self.ma10, self.ma30, self.ma60, self.ma90, self.ma120]
            .iter()
            .filter(|&&v| v > 0.0)
            .count()
    }

    /// 均线粘合度：最大间距 / 最小均线值
    pub fn spread_ratio(&self) -> f64 {
        let values: Vec<f64> = [self.ma10, self.ma30, self.ma60, self.ma90, self.ma120]
            .into_iter()
            .filter(|&v| v > 0.0)
            .collect();
        if values.len() < 3 {
            return f64::MAX;
        }
        let max_ma = values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let min_ma = values.iter().cloned().fold(f64::INFINITY, f64::min);
        if min_ma == 0.0 {
            return f64::MAX;
        }
        (max_ma - min_ma) / min_ma
    }

    /// 是否均线粘合
    pub fn is_converging(&self, threshold: f64) -> bool {
        self.spread_ratio() <= threshold
    }
}

fn simple_ma(data: &[f64], period: usize) -> Option<f64> {
    if data.len() < period || period == 0 {
        return None;
    }
    let sum: f64 = data[data.len() - period..].iter().sum();
    Some(sum / period as f64)
}

/// 倚天剑检测：MA30 金叉上穿其他均线
/// 返回 (是否金叉, 穿越了哪些均线)
fn detect_yitianjian(current: &FiveLineMA, prev: &FiveLineMA) -> (bool, Vec<&'static str>) {
    let mut crossed = Vec::new();

    let checks: [(&str, f64, f64); 4] = [
        ("MA10", current.ma10, prev.ma10),
        ("MA60", current.ma60, prev.ma60),
        ("MA90", current.ma90, prev.ma90),
        ("MA120", current.ma120, prev.ma120),
    ];

    for (name, cur_ma, prev_ma) in checks {
        if prev_ma > 0.0 && prev.ma30 > 0.0 {
            // 前一日 MA30 在下，当日 MA30 在上 → 金叉上穿
            if prev.ma30 <= prev_ma && current.ma30 > cur_ma {
                crossed.push(name);
            }
        }
    }

    (!crossed.is_empty(), crossed)
}

/// 策略分析结果
#[derive(Debug, Clone)]
pub struct MaBlossomResult {
    /// 当前均线形态
    pub pattern: MaPattern,
    /// 均线粘合度百分比
    pub spread_pct: f64,
    /// 最新信号
    pub latest_signal: Option<Signal>,
    /// 五线值
    pub ma: Option<FiveLineMA>,
    /// 均线排列描述
    pub alignment_desc: String,
}

/// 扫描 K 线数据，识别当前策略状态
pub fn analyze(klines: &[KLine], config: &MaBlossomConfig) -> MaBlossomResult {
    let ma_series = FiveLineMA::compute_all(klines);
    if ma_series.len() < 2 {
        return MaBlossomResult {
            pattern: MaPattern::None,
            spread_pct: 0.0,
            latest_signal: None,
            ma: None,
            alignment_desc: "数据不足".to_string(),
        };
    }

    let current_ma = match ma_series.last().and_then(|m| m.clone()) {
        Some(m) => m,
        None => {
            return MaBlossomResult {
                pattern: MaPattern::None,
                spread_pct: 0.0,
                latest_signal: None,
                ma: None,
                alignment_desc: "均线数据不足".to_string(),
            };
        }
    };

    let spread_pct = current_ma.spread_ratio() * 100.0;
    let is_converging = current_ma.is_converging(config.convergence_threshold);

    // 获取前一日均线
    let prev_ma = ma_series
        .iter()
        .rev()
        .skip(1)
        .find_map(|m| m.clone());

    // 检测倚天剑
    let (yitianjian, crossed_lines) = match prev_ma {
        Some(ref prev) => detect_yitianjian(&current_ma, prev),
        None => (false, vec![]),
    };

    // 检测回踩确认：突破后价格缩量回踩 MA30
    let is_pullback = check_pullback(klines, &ma_series, config);

    // 确定当前形态
    let pattern = if is_pullback {
        MaPattern::PullbackConfirm
    } else if yitianjian && is_converging {
        MaPattern::YitianjianBreakout
    } else if yitianjian {
        MaPattern::YitianjianBreakout
    } else if is_converging {
        MaPattern::Converging
    } else if current_ma.ma10 > current_ma.ma30
        && current_ma.ma30 > current_ma.ma60
        && current_ma.ma60 > 0.0
    {
        MaPattern::BullishAligned
    } else if current_ma.ma10 < current_ma.ma30
        && current_ma.ma30 < current_ma.ma60
        && current_ma.ma60 > 0.0
    {
        MaPattern::BearishAligned
    } else {
        MaPattern::None
    };

    // 生成信号
    let latest_signal = if pattern == MaPattern::PullbackConfirm {
        let last_close = klines.last().map(|k| k.close).unwrap_or(0.0);
        let reason = if is_converging {
            "均线粘合+倚天剑突破后缩量回踩MA30，黄金坑买点".to_string()
        } else {
            format!(
                "倚天剑突破后回踩确认，穿越均线: {}",
                crossed_lines.join(", ")
            )
        };
        Some(Signal::Buy {
            date: klines.last().map(|k| k.date.clone()).unwrap_or_default(),
            price: last_close,
            reason,
        })
    } else if yitianjian && is_converging {
        Some(Signal::Buy {
            date: klines.last().map(|k| k.date.clone()).unwrap_or_default(),
            price: klines.last().map(|k| k.close).unwrap_or(0.0),
            reason: format!(
                "倚天剑突破！MA30金叉上穿: {}，均线粘合度 {:.1}%",
                crossed_lines.join(", "),
                spread_pct
            ),
        })
    } else {
        // 止损检查
        let last_close = klines.last().map(|k| k.close).unwrap_or(0.0);
        if last_close < current_ma.ma30 * (1.0 - config.stop_loss_pct)
            && current_ma.ma30 > 0.0
        {
            Some(Signal::Sell {
                date: klines.last().map(|k| k.date.clone()).unwrap_or_default(),
                price: last_close,
                reason: format!(
                    "跌破MA30({:.2})止损，跌幅超出{:.1}%",
                    current_ma.ma30,
                    config.stop_loss_pct * 100.0
                ),
            })
        } else {
            None
        }
    };

    let alignment_desc = if yitianjian {
        format!(
            "倚天剑形态：MA30({:.2}) 金叉上穿 [{}]",
            current_ma.ma30,
            crossed_lines.join(", ")
        )
    } else {
        format!(
            "MA10:{:.2} MA30:{:.2} MA60:{:.2} MA90:{:.2} MA120:{:.2} | 粘合度:{:.1}%",
            current_ma.ma10,
            current_ma.ma30,
            current_ma.ma60,
            current_ma.ma90,
            current_ma.ma120,
            spread_pct
        )
    };

    MaBlossomResult {
        pattern,
        spread_pct,
        latest_signal,
        ma: Some(current_ma),
        alignment_desc,
    }
}

/// 检测回踩确认：突破后 N 天内缩量回踩 MA30
fn check_pullback(
    klines: &[KLine],
    ma_series: &[Option<FiveLineMA>],
    config: &MaBlossomConfig,
) -> bool {
    if klines.len() < 5 || ma_series.len() < 5 {
        return false;
    }

    // 回溯找到倚天剑突破日
    let len = klines.len();
    let mut breakout_idx: Option<usize> = None;

    for i in (1..len - 1).rev() {
        let cur = match &ma_series[i] {
            Some(m) => m,
            None => continue,
        };
        let prev = match &ma_series[i - 1] {
            Some(m) => m,
            None => continue,
        };
        let (is_yj, _) = detect_yitianjian(cur, prev);
        if is_yj {
            breakout_idx = Some(i);
            break;
        }
    }

    let breakout_idx = match breakout_idx {
        Some(i) => i,
        None => return false,
    };

    // 突破日距今不超过 pullback_days
    let days_since = len - 1 - breakout_idx;
    if days_since == 0 || days_since > config.pullback_days {
        return false;
    }

    // 突破后回踩条件：
    // 1. 当前价格在 MA30 附近（±2%）
    // 2. 当前成交量 < 突破日成交量（缩量）
    let breakout_vol = klines[breakout_idx].volume;
    let current = &klines[len - 1];
    let ma30 = ma_series[len - 1]
        .as_ref()
        .map(|m| m.ma30)
        .unwrap_or(0.0);

    if ma30 == 0.0 {
        return false;
    }

    let price_near_ma30 = (current.close - ma30).abs() / ma30 <= 0.02;
    let volume_shrunk = current.volume < breakout_vol * config.volume_shrink_ratio;

    price_near_ma30 && volume_shrunk
}

/// 完整回测：扫描历史生成买卖信号对
#[derive(Debug, Clone)]
pub struct BacktestTrade {
    pub buy_date: String,
    pub buy_price: f64,
    pub sell_date: String,
    pub sell_price: f64,
    pub profit_pct: f64,
    pub hold_days: usize,
}

/// 回测结果
pub struct BacktestResult {
    pub trades: Vec<BacktestTrade>,
    pub total_return_pct: f64,
    pub win_rate: f64,
    pub max_drawdown_pct: f64,
    pub initial_capital: f64,
    pub final_capital: f64,
}

/// 运行回测
pub fn backtest(klines: &[KLine], config: &MaBlossomConfig, initial_capital: f64) -> BacktestResult {
    let ma_series = FiveLineMA::compute_all(klines);
    let mut trades: Vec<BacktestTrade> = Vec::new();
    let mut position: Option<BacktestTrade> = None;

    let mut i = 120; // 从第120天开始（均线数据充足）
    while i < klines.len() {
        let cur_ma = match &ma_series[i] {
            Some(m) => m,
            None => {
                i += 1;
                continue;
            }
        };
        let prev_ma = match &ma_series[i - 1] {
            Some(m) => m,
            None => {
                i += 1;
                continue;
            }
        };

        let is_converging = cur_ma.is_converging(config.convergence_threshold);
        let (is_yj, _) = detect_yitianjian(cur_ma, prev_ma);

        // 买入条件：均线粘合 + 倚天剑突破
        if position.is_none() && is_converging && is_yj {
            let buy_price = klines[i].close;
            position = Some(BacktestTrade {
                buy_date: klines[i].date.clone(),
                buy_price,
                sell_date: String::new(),
                sell_price: 0.0,
                profit_pct: 0.0,
                hold_days: 0,
            });
            i += 1;
            continue;
        }

        // 卖出条件：跌破 MA30 止损
        if let Some(ref mut trade) = position {
            let ma30 = cur_ma.ma30;
            let close = klines[i].close;
            if close < ma30 * (1.0 - config.stop_loss_pct) {
                trade.sell_date = klines[i].date.clone();
                trade.sell_price = close;
                trade.profit_pct = (close - trade.buy_price) / trade.buy_price * 100.0;
                trade.hold_days = i
                    - klines
                        .iter()
                        .position(|k| k.date == trade.buy_date)
                        .unwrap_or(i);
                trades.push(trade.clone());
                position = None;
            }
        }

        i += 1;
    }

    // 强制平仓
    if let Some(mut trade) = position {
        let last = klines.last().unwrap();
        trade.sell_date = last.date.clone();
        trade.sell_price = last.close;
        trade.profit_pct = (last.close - trade.buy_price) / trade.buy_price * 100.0;
        trade.hold_days = klines.len() - 1
            - klines
                .iter()
                .position(|k| k.date == trade.buy_date)
                .unwrap_or(0);
        trades.push(trade);
    }

    // 统计
    let win_count = trades.iter().filter(|t| t.profit_pct > 0.0).count();
    let win_rate = if trades.is_empty() {
        0.0
    } else {
        win_count as f64 / trades.len() as f64 * 100.0
    };

    let total_return = trades.iter().map(|t| t.profit_pct).sum::<f64>();
    let final_capital = initial_capital * (1.0 + total_return / 100.0);

    // 最大回撤（简化：单笔最大亏损）
    let max_drawdown = trades
        .iter()
        .map(|t| t.profit_pct)
        .fold(0.0f64, |a, b| a.min(b))
        .abs();

    BacktestResult {
        trades,
        total_return_pct: total_return,
        win_rate,
        max_drawdown_pct: max_drawdown,
        initial_capital,
        final_capital,
    }
}

/// 生成策略分析文本（可嵌入 LLM Prompt）
pub fn format_strategy_summary(result: &MaBlossomResult) -> String {
    let mut lines = vec![
        "## 五线开花策略信号".to_string(),
        format!("- 均线形态: **{}**", result.pattern.label()),
        format!("- 均线粘合度: **{:.1}%**", result.spread_pct),
    ];

    if let Some(ref ma) = result.ma {
        lines.push(format!(
            "- 五线位置: MA10={:.2} MA30={:.2} MA60={:.2} MA90={:.2} MA120={:.2}",
            ma.ma10, ma.ma30, ma.ma60, ma.ma90, ma.ma120
        ));
    }

    lines.push(format!("- 排列状态: {}", result.alignment_desc));

    if let Some(ref signal) = result.latest_signal {
        match signal {
            Signal::Buy { price, reason, .. } => {
                lines.push(format!("- ⚠️ **买入信号**: 价格 {:.2}, 原因: {}", price, reason));
            }
            Signal::Sell { price, reason, .. } => {
                lines.push(format!("- ⚠️ **卖出信号**: 价格 {:.2}, 原因: {}", price, reason));
            }
        }
    }

    lines.push(String::new());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_klines(closes: &[f64]) -> Vec<KLine> {
        closes
            .iter()
            .enumerate()
            .map(|(i, &c)| KLine {
                code: "000001".into(),
                date: format!("2024-{:02}-{:02}", 1 + i as u32 / 30, 1 + i as u32 % 28),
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
    fn test_convergence_detection() {
        // 模拟均线粘合：所有价格在 10.0 附近
        let mut closes = vec![10.0; 150];
        // 最后几天小幅波动
        closes[145] = 10.05;
        closes[146] = 10.03;
        closes[147] = 10.01;
        closes[148] = 10.02;
        closes[149] = 10.00;

        let klines = make_klines(&closes);
        let ma_series = FiveLineMA::compute_all(&klines);
        let last_ma = ma_series.last().unwrap().as_ref().unwrap();
        let spread = last_ma.spread_ratio();

        assert!(spread < 0.015, "均线应粘合，实际粘合度: {:.4}%", spread * 100.0);
    }

    #[test]
    fn test_yitianjian_detection() {
        // 构造倚天剑形态：MA30 从下方上穿其他均线
        // 前一日 MA30 < 其他均线，当日 MA30 > 其他均线
        let prev = FiveLineMA {
            ma10: 10.5,
            ma30: 10.2,
            ma60: 10.4,
            ma90: 10.35,
            ma120: 10.3,
        };
        let cur = FiveLineMA {
            ma10: 10.5,
            ma30: 10.6, // MA30 上穿
            ma60: 10.4,
            ma90: 10.35,
            ma120: 10.3,
        };

        let (is_yj, crossed) = detect_yitianjian(&cur, &prev);
        assert!(is_yj, "应检测到倚天剑金叉");
        assert!(!crossed.is_empty(), "应有穿越的均线");
    }

    #[test]
    fn test_no_false_signal_on_divergence() {
        // 均线发散时不应有信号
        let mut closes = Vec::new();
        for i in 0..150 {
            closes.push(10.0 + i as f64 * 0.1);
        }
        let klines = make_klines(&closes);
        let result = analyze(&klines, &MaBlossomConfig::default());
        assert!(
            result.pattern != MaPattern::Converging,
            "发散均线不应判定为粘合"
        );
    }
}

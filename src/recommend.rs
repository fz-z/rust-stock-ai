//! 股票推荐模块
//!
//! 技术面打分初筛 → LLM 横向对比精选。

use std::sync::Arc;
use tokio::sync::Semaphore;

use crate::data::{MultiProvider, Quote};
use crate::data::sector::MultiSectorProvider;
use crate::indicator::TechnicalIndicators;
use crate::llm::LlmClient;
use crate::news::NewsClient;
use serde::Deserialize;

/// 推荐股票
#[derive(Debug, Clone, serde::Serialize)]
pub struct RecommendedStock {
    pub code: String,
    pub name: String,
    pub score: u32,
    pub price: f64,
    pub change_pct: f64,
    pub reason: String,
    pub action: String,
    pub risk_level: String,
    pub buy_price: Option<f64>,
    pub stop_loss: Option<f64>,
    pub target_price: Option<f64>,
}

/// 推荐结果
#[derive(Debug, Clone, serde::Serialize)]
pub struct RecommendationResult {
    pub sector: String,
    pub total: usize,
    pub recommendations: Vec<RecommendedStock>,
}

/// 带评分的候选股（内部使用）
struct ScoredStock {
    code: String,
    name: String,
    score: u32,
    quote: Quote,
    indicators: TechnicalIndicators,
}

/// 技术面打分（5 维度，满分 100）
pub fn score_stock(indicators: &TechnicalIndicators, quote: &Quote) -> u32 {
    let mut score = 0u32;

    // 1. 趋势 (20分) — 多头排列
    if indicators.ma.is_bullish() {
        score += 20;
    } else if indicators.ma.ma5 > indicators.ma.ma10 {
        score += 10;
    }

    // 2. 动量 (20分) — MACD
    if indicators.macd.macd > 0.0 {
        score += 20;
    } else if indicators.macd.dif > indicators.macd.dea {
        score += 10;
    }

    // 3. 超买超卖 (20分) — RSI
    let rsi = (indicators.rsi.rsi6 + indicators.rsi.rsi12) / 2.0;
    if (30.0..=70.0).contains(&rsi) {
        score += 20;
    } else if (20.0..30.0).contains(&rsi) || (rsi > 70.0 && rsi <= 80.0) {
        score += 10;
    }

    // 4. 量价 (20分) — 量比
    let vr = indicators.volume.volume_ratio;
    if (0.8..=2.0).contains(&vr) {
        score += 20;
    } else if vr > 2.0 && vr <= 3.0 {
        score += 10;
    } else if (0.5..0.8).contains(&vr) {
        score += 10;
    }

    // 5. 乖离 (20分)
    let dev = indicators.ma.deviation_rate(quote.price).abs();
    if dev < 5.0 {
        score += 20;
    } else if dev < 10.0 {
        score += 10;
    }

    score
}

fn build_comparison_prompt(
    sector_name: &str,
    candidates: &[(ScoredStock, String)],
) -> String {
    let mut stocks_text = String::new();
    for (i, (c, news_text)) in candidates.iter().enumerate() {
        stocks_text.push_str(&format!(
            r#"### {}. {} ({})
现价: {:.2}  涨跌: {:+.2}%  得分: {}/100
均线: MA5={:.2} MA10={:.2} MA20={:.2}（{}）
MACD: DIF={:.4} DEA={:.4} MACD柱={:.4}（{}）
KDJ: K={:.1} D={:.1} J={:.1}
RSI(6/12): {:.1}/{:.1}
量比: {:.2}
乖离率: {:.1}%
新闻: {}
"#,
            i + 1,
            c.name,
            c.code,
            c.quote.price,
            c.quote.change_percent,
            c.score,
            c.indicators.ma.ma5,
            c.indicators.ma.ma10,
            c.indicators.ma.ma20,
            if c.indicators.ma.is_bullish() { "多头" } else { "非多头" },
            c.indicators.macd.dif,
            c.indicators.macd.dea,
            c.indicators.macd.macd,
            if c.indicators.macd.macd > 0.0 { "红柱" } else { "绿柱" },
            c.indicators.kdj.k,
            c.indicators.kdj.d,
            c.indicators.kdj.j,
            c.indicators.rsi.rsi6,
            c.indicators.rsi.rsi12,
            c.indicators.volume.volume_ratio,
            c.indicators.ma.deviation_rate(c.quote.price),
            if news_text.is_empty() || news_text == "暂无相关新闻" {
                "暂无"
            } else {
                &news_text[..news_text.len().min(200)]
            },
        ));
    }

    format!(
        r#"你是一位专业股票分析师。从以下 {} 只候选股中选出最值得投资的 2-3 只股票。

## 板块: {}

{}

## 要求

请严格按照以下 JSON 格式输出（不要输出其他内容）：

```json
[{{
  "code": "股票代码",
  "reason": "推荐理由（50字以内）",
  "action": "买入/观望",
  "risk_level": "低/中/高",
  "buy_price": 买入价或null,
  "stop_loss": 止损价或null,
  "target_price": 目标价或null
}}]
```

选股原则：
1. 优先多头排列、MACD 红柱、RSI 正常的股票
2. 淘汰乖离率过高（>10%）的股票
3. 结合新闻舆情判断风险
4. 按推荐度排序，最推荐的排第一

⚠️ 以上分析仅供参考，不构成投资建议。"#,
        candidates.len(),
        sector_name,
        stocks_text,
    )
}

fn parse_comparison_result(
    response: &str,
    candidates: &[(ScoredStock, String)],
    limit: usize,
) -> Vec<RecommendedStock> {
    // 尝试提取 JSON 数组
    let json_text = if let Some(start) = response.find("[{") {
        if let Some(end) = response.rfind("}]") {
            &response[start..=end + 1]
        } else {
            response
        }
    } else {
        response
    };

    #[derive(Deserialize)]
    struct LlmRecommendation {
        code: String,
        reason: Option<String>,
        action: Option<String>,
        risk_level: Option<String>,
        buy_price: Option<f64>,
        stop_loss: Option<f64>,
        target_price: Option<f64>,
    }

    if let Ok(parsed) = serde_json::from_str::<Vec<LlmRecommendation>>(json_text) {
        return parsed.into_iter().take(limit).map(|r| {
            let matched = candidates.iter().find(|(c, _)| c.code == r.code);
            let (score, price, change_pct, name) = match matched {
                Some((c, _)) => (c.score, c.quote.price, c.quote.change_percent, c.name.clone()),
                None => (0, 0.0, 0.0, r.code.clone()),
            };
            RecommendedStock {
                code: r.code.clone(),
                name,
                score,
                price,
                change_pct,
                reason: r.reason.unwrap_or_default(),
                action: r.action.unwrap_or_else(|| "观望".into()),
                risk_level: r.risk_level.unwrap_or_else(|| "中".into()),
                buy_price: r.buy_price,
                stop_loss: r.stop_loss,
                target_price: r.target_price,
            }
        }).collect();
    }

    // 降级：返回前 N 个候选
    candidates.iter().take(limit).map(|(c, _)| {
        RecommendedStock {
            code: c.code.clone(),
            name: c.name.clone(),
            score: c.score,
            price: c.quote.price,
            change_pct: c.quote.change_percent,
            reason: format!("技术面得分 {}/100", c.score),
            action: if c.score >= 60 { "关注".into() } else { "观望".into() },
            risk_level: if c.score >= 70 { "低".into() } else { "中".into() },
            buy_price: None,
            stop_loss: None,
            target_price: None,
        }
    }).collect()
}

// ─── 推荐流水线 ───

/// 推荐流水线入口
pub async fn run_recommend(
    sector: &str,
    count: usize,
    provider: Arc<MultiProvider>,
    sector_provider: &MultiSectorProvider,
    news: Option<&NewsClient>,
    llm: Option<&LlmClient>,
) -> Result<RecommendationResult, String> {
    let limit = std::cmp::max(count, 1);

    // 1. 获取板块成分股
    let stock_codes = sector_provider.get_sector_stocks(sector).await
        .map_err(|e| format!("获取板块成分股失败: {}", e))?;

    if stock_codes.is_empty() {
        return Err(format!("板块 {} 没有成分股", sector));
    }

    let total = stock_codes.len();
    tracing::info!("板块 {} 共 {} 只成分股", sector, total);

    // 2. 并发获取行情 + K 线 + 打分
    let semaphore = Arc::new(Semaphore::new(3));
    let mut handles = Vec::new();

    for code in &stock_codes {
        let code = code.clone();
        let sem = Arc::clone(&semaphore);
        let provider = Arc::clone(&provider);

        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire().await;

            let quote = provider.get_quote(&code).await.ok()?;
            let klines = provider.get_klines(&code, 60).await.unwrap_or_default();
            if klines.is_empty() {
                return None;
            }

            let indicators = TechnicalIndicators::from_klines(&klines);
            let score = score_stock(&indicators, &quote);

            Some(ScoredStock {
                code,
                name: quote.name.clone(),
                score,
                quote,
                indicators,
            })
        }));
    }

    let mut candidates: Vec<ScoredStock> = Vec::new();
    for handle in handles {
        if let Ok(Some(c)) = handle.await {
            candidates.push(c);
        }
    }

    // 3. 按得分排序，取 Top 5（或全部如果 ≤ 5）
    candidates.sort_by(|a, b| b.score.cmp(&a.score));
    let top_n = if candidates.len() <= 5 { candidates.len() } else { 5 };
    let top_candidates: Vec<ScoredStock> = candidates.into_iter().take(top_n).collect();

    // 4. LLM 精选
    let llm = match llm {
        Some(c) => c,
        None => {
            // 降级：直接返回技术面排名
            let recommendations: Vec<RecommendedStock> = top_candidates
                .into_iter()
                .take(limit)
                .map(|c| RecommendedStock {
                    code: c.code,
                    name: c.name,
                    score: c.score,
                    price: c.quote.price,
                    change_pct: c.quote.change_percent,
                    reason: format!("技术面得分 {}/100", c.score),
                    action: if c.score >= 60 { "关注".into() } else { "观望".into() },
                    risk_level: if c.score >= 70 { "低".into() } else { "中".into() },
                    buy_price: None,
                    stop_loss: None,
                    target_price: None,
                })
                .collect();

            return Ok(RecommendationResult {
                sector: sector.to_string(),
                total,
                recommendations,
            });
        }
    };

    // 为 Top 5 获取新闻
    let mut detailed_candidates = Vec::new();
    for c in top_candidates {
        let news_text = match news {
            Some(nc) => {
                match nc.search_stock_news(&c.code, &c.name, 3).await {
                    Ok(items) => crate::news::format_news_for_prompt(&items),
                    Err(_) => String::new(),
                }
            }
            None => String::new(),
        };

        detailed_candidates.push((c, news_text));
    }

    // 5. 构建 LLM 横向对比 prompt
    let prompt = build_comparison_prompt(sector, &detailed_candidates);

    let response = llm.chat_simple(&prompt).await
        .map_err(|e| format!("LLM 调用失败: {}", e))?;

    // 6. 解析结果
    let recommendations = parse_comparison_result(&response, &detailed_candidates, limit);

    Ok(RecommendationResult {
        sector: sector.to_string(),
        total,
        recommendations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{KLine, Quote};

    fn make_klines(prices: &[f64], volumes: &[f64]) -> Vec<KLine> {
        prices.iter().enumerate().map(|(i, &p)| KLine {
            code: "000001".into(),
            date: format!("2026-{:02}-{:02}", 1 + i as u32 / 30, 1 + i as u32 % 28),
            open: p * 0.99,
            high: p * 1.02,
            low: p * 0.98,
            close: p,
            volume: volumes[i],
            amount: None,
        }).collect()
    }

    #[test]
    fn test_score_bullish_stock() {
        let prices: Vec<f64> = (0..60).map(|i| 10.0 + i as f64 * 0.01).collect();
        let volumes: Vec<f64> = vec![1_000_000.0; 60];
        let klines = make_klines(&prices, &volumes);
        let indicators = TechnicalIndicators::from_klines(&klines);
        let quote = Quote {
            code: "000001".into(), name: "测试".into(),
            price: *prices.last().unwrap(),
            change: 0.0, change_percent: 0.0,
            volume: 1_000_000.0, amount: 10_000_000.0,
            high: 11.0, low: 10.0, open: 10.5, prev_close: 10.4,
        };

        let score = score_stock(&indicators, &quote);
        assert!(score >= 50, "多头排列应得较高分，实际: {}", score);
    }

    #[test]
    fn test_score_bearish_stock() {
        let prices: Vec<f64> = (0..60).map(|i| 20.0 - i as f64 * 0.02).collect();
        let volumes: Vec<f64> = vec![500_000.0; 60];
        let klines = make_klines(&prices, &volumes);
        let indicators = TechnicalIndicators::from_klines(&klines);
        let quote = Quote {
            code: "000002".into(), name: "测试2".into(),
            price: *prices.last().unwrap(),
            change: 0.0, change_percent: 0.0,
            volume: 500_000.0, amount: 5_000_000.0,
            high: 20.0, low: 18.0, open: 19.5, prev_close: 19.6,
        };

        let score = score_stock(&indicators, &quote);
        assert!(score < 60, "下跌趋势应得较低分，实际: {}", score);
    }

    #[test]
    fn test_score_ranges() {
        let prices: Vec<f64> = vec![10.0; 60];
        let volumes: Vec<f64> = vec![1_000_000.0; 60];
        let klines = make_klines(&prices, &volumes);
        let indicators = TechnicalIndicators::from_klines(&klines);
        let quote = Quote {
            code: "000003".into(), name: "测试3".into(),
            price: 10.0, change: 0.0, change_percent: 0.0,
            volume: 1_000_000.0, amount: 10_000_000.0,
            high: 10.0, low: 10.0, open: 10.0, prev_close: 10.0,
        };

        let score = score_stock(&indicators, &quote);
        assert!(score <= 100, "Score should not exceed 100: {}", score);
    }
}

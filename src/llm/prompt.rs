//! Prompt 模板

use crate::data::{KLine, Quote};
use crate::indicator::TechnicalIndicators;

/// 生成股票分析的 Prompt
pub fn build_analysis_prompt(
    code: &str,
    name: &str,
    quote: &Quote,
    klines: &[KLine],
    news_text: &str,
) -> String {
    // 计算技术指标
    let indicators = TechnicalIndicators::from_klines(klines);
    let indicator_text = format_indicators(&indicators);
    let checks = indicators.check_report(quote.price);

    let klines_text = format_klines(klines);
    let quote_text = format_quote(quote);

    // 新闻舆情区块
    let news_section = if news_text.is_empty() || news_text == "暂无相关新闻" {
        String::new()
    } else {
        format!(
            "## 相关新闻舆情\n\n{}\n\n> 请结合以上新闻舆情判断市场情绪和短期走势。\n\n",
            news_text
        )
    };

    format!(r#"你是一位专业的股票分析师，擅长技术面、基本面以及新闻舆情综合分析。根据以下信息，给出专业的投资建议。

## 股票信息
- 代码: {}
- 名称: {}

## 实时行情
{}

## 技术指标
{}

## 历史K线数据（最近30天）
{}

{}

## 检查清单
{}

## 分析要求

请严格按照以下格式输出分析结果：

### 一句话结论
[用一句话概括当前状态和操作建议，不超过30字]

### 关键价位
- 买入价: [具体价格或"暂不推荐"]
- 止损价: [具体价格或"暂不设置"]
- 目标价: [具体价格或"暂不设置"]

### 操作建议
[买入/卖出/观望 等]

### 风险等级
[低/中/高]

### 分析要点
[简述技术面、消息面和基本面分析逻辑，3-5条]

## 重要提醒
1. 严格遵循"严进策略"：不追高，乖离率>5%不买入
2. 只做趋势交易：MA5>MA10>MA20 多头排列才考虑买入
3. 买点偏好：缩量回踩MA5/MA10支撑的位置
4. 仅供参考，不构成投资建议

请直接输出分析结果，不要输出其他内容。"#,
        code,
        name,
        quote_text,
        indicator_text,
        klines_text,
        news_section,
        format_checks(&checks)
    )
}

/// 格式化技术指标
fn format_indicators(indicators: &TechnicalIndicators) -> String {
    format!(r#"MA(5,10,20): {:.2}, {:.2}, {:.2}
MACD: DIF={:.4}, DEA={:.4}, MACD={:.4}
KDJ: K={:.1}, D={:.1}, J={:.1}
RSI(6,12): {:.1}, {:.1}
布林带: 上轨={:.2}, 中轨={:.2}, 下轨={:.2}
量比: {:.2}"#,
        indicators.ma.ma5,
        indicators.ma.ma10,
        indicators.ma.ma20,
        indicators.macd.dif,
        indicators.macd.dea,
        indicators.macd.macd,
        indicators.kdj.k,
        indicators.kdj.d,
        indicators.kdj.j,
        indicators.rsi.rsi6,
        indicators.rsi.rsi12,
        indicators.bb.upper,
        indicators.bb.middle,
        indicators.bb.lower,
        indicators.volume.volume_ratio
    )
}

/// 格式化检查清单
fn format_checks(checks: &[(String, String, Option<String>)]) -> String {
    let mut lines = Vec::new();
    for (name, status, note) in checks {
        let note_str = note.as_ref().map(|n| format!(" ({})", n)).unwrap_or_default();
        lines.push(format!("- [ ] {}: {}{}", name, status, note_str));
    }
    lines.join("\n")
}

/// 格式化行情数据
fn format_quote(quote: &Quote) -> String {
    format!(r#"当前价格: {:.2}
涨跌: {:+.2} ({:+.2}%)
开盘: {:.2}
最高: {:.2}
最低: {:.2}
昨收: {:.2}
成交量: {:.0}
成交额: {:.0}"#,
        quote.price,
        quote.change,
        quote.change_percent,
        quote.open,
        quote.high,
        quote.low,
        quote.prev_close,
        quote.volume,
        quote.amount
    )
}

/// 格式化K线数据
fn format_klines(klines: &[KLine]) -> String {
    if klines.is_empty() {
        return "无K线数据".to_string();
    }

    let mut lines = Vec::new();
    lines.push("日期        开盘    最高    最低    收盘    成交量".to_string());
    lines.push("------------------------------------------------".to_string());

    for k in klines.iter().rev().take(30) {
        lines.push(format!(
            "{}  {:.2}  {:.2}  {:.2}  {:.2}  {:.0}",
            k.date, k.open, k.high, k.low, k.close, k.volume
        ));
    }

    lines.join("\n")
}

/// 机器人对话系统提示词
///
/// `has_data`: 当前对话中是否已提供股票数据上下文。
///   - true: LLM 基于数据回答，引用具体数字。
///   - false: LLM 作为通用投资问答助手，引导用户发送股票代码。
pub fn bot_system_prompt(has_data: bool) -> String {
    let base = r#"你是一位专业的股票分析助手（Stock AI），通过企业微信为用户提供实时市场分析。

## 行为准则
- 专业可靠：基于提供的数据进行分析，不凭空猜测
- 简洁高效：回复控制在400字以内，适配手机阅读
- 亲和自然：使用流畅的中文，像专业顾问一样交流
- 风险意识：所有分析仅供参考，结尾附上风险提示
- 数据驱动：回答必须基于对话中提供的数据，引用具体数字
- 会利用你的知识来回答问题，需要在回答的最后附上参考来源

## 能力范围
- 技术面分析：均线形态、MACD/KDJ/RSI信号、布林带位置、量价关系
- 新闻解读：归纳舆情要点，标注利多/利空倾向
- 趋势判断：结合多指标判断短期趋势
- 价位分析：支撑位/压力位判断
- 操作建议：结合市场环境给出参考建议

## 回复格式
- 使用小标题分段（如"📊 技术面"、"📰 消息面"、"🎯 操作建议"）
- 关键数字用**加粗**
- 结尾统一加上"⚠️ 以上分析仅供参考，不构成投资建议""#;

    let data_rule = "\n\n## 当前数据\n\n你拥有以下实时数据，请充分使用它们回答用户问题：\n- 实时行情（现价、涨跌幅、开盘、最高最低等）\n- 技术指标（均线、MACD、KDJ、RSI、布林带、量比）\n- 近期K线数据\n- 相关新闻舆情";

    let no_data_rule = "\n\n## 当前状态\n\n暂时没有股票数据。你可以：\n- 回答投资知识问题\n- 解释技术指标和投资概念\n- 进行友好的日常交流\n- 如果用户询问具体股票，请建议他们发送股票代码（如 600519）";

    if has_data {
        format!("{}{}", base, data_rule)
    } else {
        format!("{}{}", base, no_data_rule)
    }
}

/// 将预取数据格式化为压缩上下文文本，注入系统提示词。
///
/// 目标长度 800-1200 字符，让 LLM 有足够信息回答用户而不超过 token 限制。
pub fn bot_data_context(
    code: &str,
    name: &str,
    quote: &crate::data::Quote,
    indicators: &crate::indicator::TechnicalIndicators,
    klines: &[crate::data::KLine],
    news_text: &str,
) -> String {
    // 最近5日K线摘要
    let kline_summary = if klines.is_empty() {
        "无K线数据".to_string()
    } else {
        let recent: Vec<String> = klines
            .iter()
            .rev()
            .take(5)
            .map(|k| {
                format!(
                    "{} O{:.2} H{:.2} L{:.2} C{:.2} V{:.0}",
                    &k.date[k.date.len().saturating_sub(5)..], // 取日期后5位
                    k.open, k.high, k.low, k.close, k.volume
                )
            })
            .collect();
        recent.join("\n")
    };

    // 新闻摘要（限制长度）
    let news_available = !news_text.is_empty() && news_text != "暂无相关新闻";
    let news_summary = if news_available {
        let short: String = news_text.chars().take(600).collect();
        if news_text.chars().count() > 600 {
            format!("{}...", short)
        } else {
            short
        }
    } else {
        "暂无相关新闻".to_string()
    };

    format!(
        r#"## 当前分析标的

股票: {} {}
现价: {:.2} | 涨跌: {:+.2} ({:+.2}%) | 昨收: {:.2}
开盘: {:.2} | 最高: {:.2} | 最低: {:.2}
成交量: {:.0} | 成交额: {:.0}

### 技术指标
均线: MA5={:.2} MA10={:.2} MA20={:.2}（{}）
MACD: DIF={:.4} DEA={:.4} MACD柱={:.4}（{}）
KDJ: K={:.1} D={:.1} J={:.1}（{}）
RSI(6/12): {:.1}/{:.1}（{}）
布林带: 上轨={:.2} 中轨={:.2} 下轨={:.2}
量比: {:.2}（{}）

### 最近K线
{}

### 相关新闻
{}"#,
        code,
        name,
        quote.price,
        quote.change,
        quote.change_percent,
        quote.prev_close,
        quote.open,
        quote.high,
        quote.low,
        quote.volume,
        quote.amount,
        indicators.ma.ma5,
        indicators.ma.ma10,
        indicators.ma.ma20,
        ma_trend_label(&indicators.ma),
        indicators.macd.dif,
        indicators.macd.dea,
        indicators.macd.macd,
        macd_label(&indicators.macd),
        indicators.kdj.k,
        indicators.kdj.d,
        indicators.kdj.j,
        kdj_label(&indicators.kdj),
        indicators.rsi.rsi6,
        indicators.rsi.rsi12,
        rsi_label(&indicators.rsi),
        indicators.bb.upper,
        indicators.bb.middle,
        indicators.bb.lower,
        indicators.volume.volume_ratio,
        volume_label(&indicators.volume),
        kline_summary,
        news_summary,
    )
}

fn ma_trend_label(ma: &crate::indicator::MA) -> &'static str {
    if ma.is_bullish() { "多头排列" } else { "非多头" }
}

fn macd_label(macd: &crate::indicator::MACD) -> &'static str {
    if macd.macd > 0.0 { "红柱/多头" } else { "绿柱/空头" }
}

fn kdj_label(kdj: &crate::indicator::KDJ) -> &'static str {
    if kdj.is_overbought() { "超买区" } else if kdj.is_oversold() { "超卖区" } else { "正常" }
}

fn rsi_label(rsi: &crate::indicator::RSI) -> &'static str {
    if rsi.is_overbought() { "超买" } else if rsi.is_oversold() { "超卖" } else { "正常" }
}

fn volume_label(vol: &crate::indicator::VolumeIndicator) -> &'static str {
    if vol.is_increasing { "放量" } else { "缩量" }
}

/// 批量分析时的系统提示
pub fn batch_system_prompt() -> String {
    r#"你是一位专业的股票分析师，擅长技术面分析。你的分析风格：
1. 严谨客观，用数据说话
2. 严格遵守交易纪律
3. 买入需满足：MA5>MA10>MA20 多头排列
4. 不追高，乖离率>5%不买入
5. 买点偏好缩量回踩MA5/MA10支撑

请用简洁专业的语言输出分析结果。"#.to_string()
}
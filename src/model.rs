//! 领域模型：把原始 API 响应归一化为可渲染的 `Limit`。

use chrono::{DateTime, Local, Utc};

use crate::api::RawLimit;

/// 限额种类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitKind {
    FiveHour,
    Weekly,
    MonthlyMcp,
    /// 未能识别的 `type` 字符串（原样保留）。
    Other(String),
}

/// MCP 工具明细。
#[derive(Debug, Clone)]
pub struct ToolDetail {
    pub code: String,
    pub usage: f64,
}

/// 归一化后的单项限额。
#[derive(Debug, Clone)]
pub struct Limit {
    pub kind: LimitKind,
    /// 友好标签，如 "5 小时限额"。
    pub label: String,
    /// 周期文字，由 `unit`+`number` 推断，如 "5 小时"。
    pub window: String,
    pub used: f64,
    pub total: f64,
    /// 使用百分比 0..100。
    pub pct: f64,
    pub next_reset: Option<DateTime<Local>>,
    pub details: Vec<ToolDetail>,
}

/// 套餐信息（套餐名 + 续费日期，均可能缺失）。
#[derive(Debug, Clone, Default)]
pub struct PlanInfo {
    pub name: Option<String>,
    pub renew: Option<String>,
}

/// `unit` 原始编码 → 中文名（已确认 3=小时、5=月，其余为合理推断）。
fn unit_name(unit: i64) -> &'static str {
    match unit {
        1 => "秒",
        2 => "分钟",
        3 => "小时",
        4 => "天",
        5 => "月",
        6 => "周",
        7 => "年",
        _ => "周期",
    }
}

impl Limit {
    pub fn from_raw(raw: &RawLimit) -> Self {
        let number = raw.number.unwrap_or(0);
        let unit = raw.unit.unwrap_or(0);
        let window = format!("{number} {}", unit_name(unit));

        let raw_kind = match raw.kind.as_deref() {
            Some("TOKENS_LIMIT") => LimitKind::FiveHour,
            Some("TIME_LIMIT") => LimitKind::MonthlyMcp,
            Some(other) => LimitKind::Other(other.to_string()),
            None => LimitKind::Other("(unknown)".to_string()),
        };

        // 周限额在真实接口里 type 同样是 TOKENS_LIMIT（它是「按周计的 token 限额」），
        // 因此必须先按「窗口」判定，再看 type，否则周限额会被误标为「5 小时限额」。
        let looks_weekly = (unit == 4 && number == 7) || (unit == 6 && number == 1);

        let (kind, label) = if looks_weekly {
            (LimitKind::Weekly, "周限额".to_string())
        } else {
            match raw_kind {
                LimitKind::FiveHour => (LimitKind::FiveHour, "5 小时限额".to_string()),
                LimitKind::MonthlyMcp => (LimitKind::MonthlyMcp, "月 MCP 限额".to_string()),
                LimitKind::Weekly => (LimitKind::Weekly, "周限额".to_string()),
                LimitKind::Other(t) => (LimitKind::Other(t.clone()), format!("其它限额 ({t})")),
            }
        };

        let total = raw.usage.unwrap_or(0.0);
        let used = raw.current_value.unwrap_or(0.0);
        let pct = raw.percentage.filter(|p| *p > 0.0).unwrap_or_else(|| {
            if total > 0.0 {
                (used / total * 100.0).round().min(100.0)
            } else {
                0.0
            }
        });

        let next_reset = raw.next_reset_time.and_then(|ms| {
            DateTime::<Utc>::from_timestamp_millis(ms).map(|dt| dt.with_timezone(&Local))
        });

        let details = raw
            .usage_details
            .iter()
            .flatten()
            .map(|d| ToolDetail {
                code: d.model_code.clone().unwrap_or_else(|| "?".to_string()),
                usage: d.usage.unwrap_or(0.0),
            })
            .filter(|d| d.usage > 0.0)
            .collect();

        Self {
            kind,
            label,
            window,
            used,
            total,
            pct,
            next_reset,
            details,
        }
    }

    /// 是否为 token 计数的限额（5 小时窗 / 周窗）——决定用 M/K 还是千分位展示。
    pub fn is_token_kind(&self) -> bool {
        matches!(self.kind, LimitKind::FiveHour | LimitKind::Weekly)
    }
}

/// 渲染顺序：5 小时 → 周 → 月 MCP → 其它。
pub fn order_key(k: &LimitKind) -> u8 {
    match k {
        LimitKind::FiveHour => 0,
        LimitKind::Weekly => 1,
        LimitKind::MonthlyMcp => 2,
        LimitKind::Other(_) => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::RawLimit;

    fn raw(json: &str) -> RawLimit {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn five_hour_normalization() {
        let r = raw(
            r#"{"type":"TOKENS_LIMIT","unit":3,"number":5,"usage":800000000,"currentValue":127694464,"percentage":15,"nextResetTime":1770648402389}"#,
        );
        let l = Limit::from_raw(&r);
        assert_eq!(l.kind, LimitKind::FiveHour);
        assert_eq!(l.window, "5 小时");
        assert_eq!(l.total, 800_000_000.0);
        assert_eq!(l.used, 127_694_464.0);
        assert_eq!(l.pct, 15.0);
        assert!(l.next_reset.is_some());
        assert!(l.is_token_kind());
    }

    #[test]
    fn monthly_mcp_details_filter_zero() {
        let r = raw(
            r#"{"type":"TIME_LIMIT","unit":5,"number":1,"usage":4000,"currentValue":1828,"percentage":45,"usageDetails":[{"modelCode":"search-prime","usage":1433},{"modelCode":"web-reader","usage":462},{"modelCode":"zread","usage":0}]}"#,
        );
        let l = Limit::from_raw(&r);
        assert_eq!(l.kind, LimitKind::MonthlyMcp);
        assert_eq!(l.window, "1 月");
        assert_eq!(l.total, 4000.0);
        assert_eq!(l.used, 1828.0);
        // 用量为 0 的 zread 应被过滤
        assert_eq!(l.details.len(), 2);
        assert_eq!(l.details[0].code, "search-prime");
        assert!(!l.is_token_kind());
    }

    #[test]
    fn weekly_fallback_by_window() {
        // 周限额的真实 type 字符串未知；模拟一个 7 天窗口的未知条目，应被识别为周限额。
        let r = raw(
            r#"{"type":"SOME_WEEKLY","unit":4,"number":7,"usage":2000,"currentValue":1040,"percentage":52}"#,
        );
        let l = Limit::from_raw(&r);
        assert_eq!(l.kind, LimitKind::Weekly);
        assert_eq!(l.label, "周限额");
        assert_eq!(l.pct, 52.0);
    }

    #[test]
    fn weekly_from_tokens_limit_window() {
        // 真实接口里周限额的 type 也是 TOKENS_LIMIT，仅靠窗口（1 周）区分。
        // 这是回归测试：修复前会被误判为「5 小时限额」。
        let r = raw(r#"{"type":"TOKENS_LIMIT","unit":6,"number":1,"percentage":23}"#);
        let l = Limit::from_raw(&r);
        assert_eq!(l.kind, LimitKind::Weekly);
        assert_eq!(l.label, "周限额");
        assert_eq!(l.pct, 23.0);
    }

    #[test]
    fn pct_derived_when_missing() {
        let r =
            raw(r#"{"type":"TOKENS_LIMIT","unit":3,"number":5,"usage":1000,"currentValue":250}"#);
        let l = Limit::from_raw(&r);
        assert_eq!(l.pct, 25.0); // 250/1000
    }
}

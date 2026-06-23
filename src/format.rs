//! 数值与时间格式化工具。

use chrono::{DateTime, Datelike, Duration, Local, Timelike};

/// 千分位整数（无小数），如 `1828` → `1,828`。
pub fn fmt_count(n: f64) -> String {
    let n = n.round() as i64;
    let neg = n < 0;
    let s = n.unsigned_abs().to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(*b as char);
    }
    if neg { format!("-{out}") } else { out }
}

/// Token 量级的人读形式，如 `127694464` → `127.7M`。
pub fn fmt_tokens(n: f64) -> String {
    let abs = n.abs();
    let v = if abs >= 1_000_000_000.0 {
        format!("{:.1}B", n / 1_000_000_000.0)
    } else if abs >= 1_000_000.0 {
        format!("{:.1}M", n / 1_000_000.0)
    } else if abs >= 1_000.0 {
        format!("{:.1}K", n / 1_000.0)
    } else {
        format!("{}", n.round() as i64)
    };
    v.trim_end_matches(".0K")
        .trim_end_matches(".0M")
        .trim_end_matches(".0B")
        .to_string()
}

/// 距离下次重置的倒计时，如 `3h 42m`、`4d 12h`、`18m`。
pub fn fmt_countdown(reset: DateTime<Local>) -> String {
    let dur = reset.signed_duration_since(Local::now());
    if dur < Duration::zero() {
        return "即将重置".to_string();
    }
    let total = dur.num_seconds();
    let days = total / 86_400;
    let hours = (total % 86_400) / 3_600;
    let mins = (total % 3_600) / 60;
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m")
    }
}

/// 本地日期时间 `YYYY-MM-DD HH:MM`。
pub fn fmt_local(dt: DateTime<Local>) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
    )
}

//! Reading times people type and writing sizes people read.

/// Seconds from "90", "90.5", "1:30" or "1:02:03.5".
pub fn parse_time(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() || text.split(':').count() > 3 {
        return None;
    }
    text.split(':').try_fold(0.0, |total, part| {
        let part = part.trim();
        // Rust also parses "inf", "nan", "-1" and "1e9"; none is a time.
        if !part.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return None;
        }
        let value: f64 = if part.is_empty() { 0.0 } else { part.parse().ok()? };
        Some(total * 60.0 + value)
    })
}

/// Seconds as m:ss or h:mm:ss, the way players show them.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s % 3600 / 60, s % 60),
    }
}

/// The same with tenths, when there are any: 1:15 or 0:07.5.
pub fn exact_clock(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    match tenths % 10 {
        0 => clock((tenths / 10) as f64),
        rest => format!("{}.{rest}", clock((tenths / 10) as f64)),
    }
}

pub fn human_size(bytes: u64) -> String {
    let mut size = bytes as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if size < 1024.0 {
            return format!("{size:.1} {unit}");
        }
        size /= 1024.0;
    }
    format!("{size:.1} TB")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        for (text, seconds) in [("90", 90.0), ("90.5", 90.5), ("1:30", 90.0), ("1:02:03.5", 3723.5)] {
            assert_eq!(parse_time(text), Some(seconds), "{text}");
        }
        for bad in ["", "abc", "-5", "1:2:3:4", "inf", "nan", "1e3", "1.2.3"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
        assert_eq!((clock(75.9), clock(3723.0)), ("1:15".into(), "1:02:03".into()));
        assert_eq!((exact_clock(7.5), exact_clock(59.96)), ("0:07.5".into(), "1:00".into()));
    }
}

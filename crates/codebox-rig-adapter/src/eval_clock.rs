//! The clock that evaluation deadlines read (`CODEBOX_EVAL_FINISH_BY`, `CODEBOX_EVAL_SHELL_FINISH_BY`).
//!
//! A replay answers stored model calls at once, so without help the harness would see more time left than
//! the stored run had and send different output limits. When `CODEBOX_EVAL_CLOCK_FILE` names a file, its
//! content sets the time: `at N` stops the clock at N seconds since the epoch, and a signed number of
//! seconds is added to the system clock. The evaluator stops the clock at the stored run's time while it
//! answers from the record, then lets it run from there once the model is asked. Without the variable, or
//! with an unreadable file, this is the system clock.

use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since the Unix epoch, shifted by the evaluation clock file when one is set.
pub(crate) fn now_secs() -> u64 {
    let real = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let offset = std::env::var_os("CODEBOX_EVAL_CLOCK_FILE")
        .and_then(|path| std::fs::read_to_string(path).ok());
    shifted(real, offset.as_deref())
}

fn shifted(real: u64, setting: Option<&str>) -> u64 {
    let Some(text) = setting.map(str::trim) else {
        return real;
    };
    if let Some(at) = text.strip_prefix("at ") {
        return at.trim().parse::<u64>().unwrap_or(real);
    }
    match text.parse::<i64>() {
        Ok(seconds) => real.saturating_add_signed(seconds),
        Err(_) => real,
    }
}

#[cfg(test)]
mod tests {
    use super::shifted;

    #[test]
    fn the_clock_file_stops_or_shifts_time_and_anything_else_leaves_it() {
        assert_eq!(shifted(1000, None), 1000);
        assert_eq!(shifted(1000, Some("37\n")), 1037);
        assert_eq!(shifted(1000, Some("-40")), 960);
        assert_eq!(shifted(10, Some("-40")), 0);
        assert_eq!(shifted(1000, Some("soon")), 1000);
        assert_eq!(shifted(1000, Some("")), 1000);
        assert_eq!(shifted(1000, Some("at 5000\n")), 5000);
        assert_eq!(shifted(1000, Some("at later")), 1000);
    }
}

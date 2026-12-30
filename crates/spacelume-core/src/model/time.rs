//! UTC 时间转换辅助：Unix 秒、100ns tick、Windows FILETIME、公历日期与日期文本。

use std::time::{SystemTime, UNIX_EPOCH};

/// 当前 Unix 时间戳（秒）；系统时钟早于 Unix 纪元时返回 0。
pub(crate) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// 100ns tick（自 0001-01-01 UTC 起）→ Unix 秒；`<= 0` 返回 0。
pub(crate) fn ticks_to_unix_seconds(ticks: i64) -> i64 {
    const UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
    if ticks <= 0 {
        return 0;
    }
    ticks
        .saturating_sub(UNIX_EPOCH_TICKS)
        .div_euclid(10_000_000)
}

/// Windows FILETIME（100ns，1601-01-01 UTC 起）→ Unix 秒；`<= 0` 返回 0。
pub(crate) fn filetime_to_unix_seconds(filetime: i64) -> i64 {
    const WINDOWS_EPOCH_SECONDS: i64 = 11_644_473_600;
    if filetime <= 0 {
        return 0;
    }
    filetime
        .div_euclid(10_000_000)
        .saturating_sub(WINDOWS_EPOCH_SECONDS)
}

/// 自 1970-01-01 起的天数 → 公历 (年, 月, 日)（Howard Hinnant 的 civil_from_days 算法）。
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// 100ns tick（UTC）→ ISO-8601 字符串（`YYYY-MM-DDTHH:MM:SSZ`）；`ticks <= 0` → `None`。
pub(crate) fn iso8601_from_ticks(ticks: i64) -> Option<String> {
    if ticks <= 0 {
        return None;
    }
    let secs = ticks_to_unix_seconds(ticks);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

/// 由 Unix 秒得到 UTC 日期 `YYYY-MM-DD`。
pub(crate) fn utc_day(unix_secs: i64) -> String {
    let (year, month, day) = civil_from_days(unix_secs.div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}

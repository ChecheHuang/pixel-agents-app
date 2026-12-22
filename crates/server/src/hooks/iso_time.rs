//! ISO 8601 時間字串與毫秒時間戳的互轉（JS 的 `new Date().toISOString()` 與 `Date.parse`）。
//! 不拉日期套件進來：hook 程式要小，而這裡只需要 UTC 的換算。

/// 一天的毫秒數。
const MS_PER_DAY: i64 = 86_400_000;
const MS_PER_HOUR: i64 = 3_600_000;
const MS_PER_MINUTE: i64 = 60_000;
const MS_PER_SECOND: i64 = 1_000;

/// 公曆日期 → 1970-01-01 起的天數（Howard Hinnant 的 days_from_civil）。
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// 天數 → 公曆日期（civil_from_days）。
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `2026-12-22T08:09:10.123Z`（跟 JS 的 toISOString 相同）。
pub fn format_iso(epoch_ms: i64) -> String {
    let days = epoch_ms.div_euclid(MS_PER_DAY);
    let in_day = epoch_ms.rem_euclid(MS_PER_DAY);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        in_day / MS_PER_HOUR,
        in_day % MS_PER_HOUR / MS_PER_MINUTE,
        in_day % MS_PER_MINUTE / MS_PER_SECOND,
        in_day % MS_PER_SECOND
    )
}

/// 現在時間的 ISO 字串。
pub fn now_iso() -> String {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    format_iso(i64::try_from(ms).unwrap_or(i64::MAX))
}

fn number(text: &str) -> Option<i64> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok()).flatten()
}

/// `Date.parse` 對 ISO 格式的子集：`YYYY-MM-DD`（UTC）、`YYYY-MM-DDTHH:MM[:SS[.fff]]` 加 `Z` 或 `±HH:MM`。
/// 沒有時區的日期時間 JS 當本地時間；Claude 的紀錄一律帶 `Z`，這裡沒有時區就當 UTC。認不得回 None。
pub fn parse_iso(text: &str) -> Option<i64> {
    let (date, time) = text.split_once('T').map_or((text, None), |(d, t)| (d, Some(t)));
    let mut parts = date.split('-');
    let (year, month, day) = (number(parts.next()?)?, number(parts.next()?)?, number(parts.next()?)?);
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let base = days_from_civil(year, month, day) * MS_PER_DAY;
    let Some(time) = time else { return Some(base) };
    let (clock, offset_ms) = if let Some(clock) = time.strip_suffix('Z') {
        (clock, 0)
    } else if let Some(at) = time.rfind(['+', '-']) {
        let (clock, zone) = time.split_at(at);
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let (hours, minutes) = zone[1..].split_once(':')?;
        (clock, sign * (number(hours)? * MS_PER_HOUR + number(minutes)? * MS_PER_MINUTE))
    } else {
        (time, 0)
    };
    let (hms, fraction) = clock.split_once('.').map_or((clock, None), |(h, f)| (h, Some(f)));
    let mut fields = hms.split(':');
    let hours = number(fields.next()?)?;
    let minutes = number(fields.next()?)?;
    let seconds = fields.next().map_or(Some(0), number)?;
    if fields.next().is_some() || hours > 24 || minutes > 59 || seconds > 59 {
        return None;
    }
    // 小數只取到毫秒（JS 也是截斷到毫秒）。
    let millis = match fraction {
        None => 0,
        Some(f) => number(&format!("{f:0<3}")[..3])?,
    };
    Some(base + hours * MS_PER_HOUR + minutes * MS_PER_MINUTE + seconds * MS_PER_SECOND + millis - offset_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_like_to_iso_string() {
        assert_eq!(format_iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(format_iso(1_766_390_950_123), "2025-12-22T08:09:10.123Z");
        assert_eq!(format_iso(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn parses_like_date_parse() {
        assert_eq!(parse_iso("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(parse_iso("2025-12-22T08:09:10.123Z"), Some(1_766_390_950_123));
        assert_eq!(parse_iso("2025-12-22T16:09:10.123+08:00"), Some(1_766_390_950_123));
        assert_eq!(parse_iso("2025-12-22T08:09:10.1234567Z"), Some(1_766_390_950_123));
        assert_eq!(parse_iso("2025-12-22"), Some(1_766_361_600_000));
        assert_eq!(parse_iso("2025-12-22T08:09Z"), Some(1_766_390_940_000));
        assert_eq!(parse_iso("not a date"), None);
        assert_eq!(parse_iso("2025-13-01T00:00:00Z"), None);
        assert_eq!(parse_iso(""), None);
    }

    #[test]
    fn round_trips() {
        for ms in [0, 1, 999, 86_399_999, 1_700_000_000_000, 4_102_444_800_000] {
            assert_eq!(parse_iso(&format_iso(ms)), Some(ms));
        }
    }
}

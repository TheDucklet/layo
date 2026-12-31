//! Zero-dependency dynamic placeholder expansion for user snippets:
//! - `{date}` / `{дата}` -> `DD.MM.YYYY`
//! - `{iso}` -> `YYYY-MM-DD`
//! - `{time}` / `{время}` -> `HH:MM`
//! - `{datetime}` / `{датавремя}` -> `DD.MM.YYYY HH:MM`
//! - `{clip}` / `{буфер}` -> clipboard text (resolved safely at OS injection time)

/// Expand date/time placeholders inside a snippet expansion string using local time
/// (`unix_ms` UTC milliseconds + `tz_offset_secs` local offset from UTC).
pub fn expand_datetime_placeholders(template: &str, unix_ms: u64, tz_offset_secs: i32) -> String {
    if !template.contains('{') {
        return template.to_string();
    }

    let local_secs = (unix_ms / 1000) as i64 + tz_offset_secs as i64;
    let (year, month, day, hour, minute) = civil_from_unix(local_secs);

    let date_ru = format!("{:02}.{:02}.{:04}", day, month, year);
    let date_iso = format!("{:04}-{:02}-{:02}", year, month, day);
    let time_hm = format!("{:02}:{:02}", hour, minute);
    let dt_ru = format!("{} {}", date_ru, time_hm);

    template
        .replace("{datetime}", &dt_ru)
        .replace("{датавремя}", &dt_ru)
        .replace("{date}", &date_ru)
        .replace("{дата}", &date_ru)
        .replace("{iso}", &date_iso)
        .replace("{time}", &time_hm)
        .replace("{время}", &time_hm)
}

/// Returns true if the expanded snippet requests live clipboard substitution.
pub fn needs_clipboard_placeholder(s: &str) -> bool {
    s.contains("{clip}") || s.contains("{буфер}")
}

/// Substitute `{clip}` / `{буфер}` placeholders with sanitized clipboard text (capped at 2048 chars).
pub fn expand_clipboard_placeholder(text: &str, clipboard: Option<&str>) -> String {
    if !needs_clipboard_placeholder(text) {
        return text.to_string();
    }
    let clip_clean: String = clipboard
        .unwrap_or("")
        .chars()
        .take(2048)
        .collect();
    text.replace("{clip}", &clip_clean)
        .replace("{буфер}", &clip_clean)
}

/// Howard Hinnant's exact civil-from-days calendar algorithm (handles all leap years, 0 deps).
fn civil_from_unix(unix_secs: i64) -> (i64, u32, u32, u32, u32) {
    let days = unix_secs.div_euclid(86_400);
    let sec_of_day = unix_secs.rem_euclid(86_400);
    let hour = (sec_of_day / 3600) as u32;
    let minute = ((sec_of_day % 3600) / 60) as u32;

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d, hour, minute)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_civil_calendar_and_placeholders() {
        // 2026-12-31 11:05:00 UTC + 3h (Moscow) = 2026-12-31 14:05
        let ts_ms: u64 = 1_798_715_100_000;
        let out = expand_datetime_placeholders("Отчёт от {дата} ({iso}) в {время}", ts_ms, 3 * 3600);
        assert_eq!(out, "Отчёт от 31.12.2026 (2026-12-31) в 14:05");
        assert_eq!(
            expand_clipboard_placeholder("Ссылка: {буфер}", Some("https://layo.dev")),
            "Ссылка: https://layo.dev"
        );
    }
}

//! The `java.util.Date` / `SimpleDateFormat` patterns used in vanilla save
//! files, computed in UTC.
//!
//! - `yyyy-MM-dd HH:mm:ss Z` (`BanEntry`, `PlayerProfileCache`), e.g.
//!   `2026-11-30 17:05:09 +0000`;
//! - `yyyy-MM-dd 'at' HH:mm:ss z` (ban expiry in kick messages);
//! - `Calendar.add(Calendar.MONTH, 1)`.
//!
//! The server writes UTC. Parsing accepts any `+HHMM` / `-HHMM` offset, so
//! files written by a Java server in another time zone read correctly.

use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since the Unix epoch (`System.currentTimeMillis()`).
#[must_use]
pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Days since 1970-01-01 to `(year, month 1..=12, day 1..=31)`.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// `(year, month, day)` to days since 1970-01-01.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

struct Fields {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
}

fn fields(millis: i64) -> Fields {
    let secs = millis.div_euclid(1000);
    let (year, month, day) = civil_from_days(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    Fields {
        year,
        month,
        day,
        hour: rem / 3600,
        minute: rem / 60 % 60,
        second: rem % 60,
    }
}

/// `yyyy-MM-dd HH:mm:ss Z` in UTC.
#[must_use]
pub fn format_zoned(millis: i64) -> String {
    let f = fields(millis);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} +0000",
        f.year, f.month, f.day, f.hour, f.minute, f.second
    )
}

/// `yyyy-MM-dd 'at' HH:mm:ss z` in UTC.
#[must_use]
pub fn format_at(millis: i64) -> String {
    let f = fields(millis);
    format!(
        "{:04}-{:02}-{:02} at {:02}:{:02}:{:02} UTC",
        f.year, f.month, f.day, f.hour, f.minute, f.second
    )
}

/// Parses `yyyy-MM-dd HH:mm:ss Z`; `None` where `SimpleDateFormat.parse`
/// throws `ParseException`.
#[must_use]
pub fn parse_zoned(text: &str) -> Option<i64> {
    let (date, rest) = text.trim().split_once(' ')?;
    let (time, zone) = rest.trim().split_once(' ')?;
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    let mut t = time.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let minute: i64 = t.next()?.parse().ok()?;
    let second: i64 = t.next()?.parse().ok()?;
    if d.next().is_some() || t.next().is_some() {
        return None;
    }
    // Lenient rollover is kept, but the fields are bounded so the date
    // arithmetic below cannot overflow (Java would wrap instead).
    const LIMIT: i64 = 1_000_000_000;
    if year.abs() > 100_000_000
        || [month, day, hour, minute, second]
            .iter()
            .any(|v| v.abs() > LIMIT)
    {
        return None;
    }
    let zone = zone.trim();
    let (sign, digits) = match zone.as_bytes().first()? {
        b'+' => (1, &zone[1..]),
        b'-' => (-1, &zone[1..]),
        _ => return None,
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let offset_minutes =
        sign * (digits[..2].parse::<i64>().ok()? * 60 + digits[2..].parse::<i64>().ok()?);
    // SimpleDateFormat is lenient: out-of-range fields roll over.
    let days = days_from_civil(year, 1, 1) + month_offset(year, month)? + day - 1;
    let secs = days * 86_400 + hour * 3600 + minute * 60 + second - offset_minutes * 60;
    secs.checked_mul(1000)
}

/// Days from January 1st to the first of `month` (lenient for any month
/// number, like `GregorianCalendar`).
fn month_offset(year: i64, month: i64) -> Option<i64> {
    let m0 = month - 1;
    let y = year + m0.div_euclid(12);
    let m = m0.rem_euclid(12) + 1;
    Some(days_from_civil(y, m, 1) - days_from_civil(year, 1, 1))
}

/// `Calendar.add(Calendar.MONTH, months)` in UTC: same day of month,
/// clamped to the target month's length.
#[must_use]
pub fn add_months(millis: i64, months: i64) -> i64 {
    let f = fields(millis);
    let total = f.year * 12 + (f.month - 1) + months;
    let (year, month) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    let day = f.day.min(days_in_month(year, month));
    let secs =
        days_from_civil(year, month, day) * 86_400 + f.hour * 3600 + f.minute * 60 + f.second;
    secs * 1000 + millis.rem_euclid(1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_and_parse() {
        // 2014-06-25 12:00:00 UTC (1.7.10 release week).
        let t = 1_403_697_600_000;
        assert_eq!(format_zoned(t), "2014-06-25 12:00:00 +0000");
        assert_eq!(format_at(t), "2014-06-25 at 12:00:00 UTC");
        assert_eq!(parse_zoned("2014-06-25 12:00:00 +0000"), Some(t));
        assert_eq!(parse_zoned("2014-06-25 15:00:00 +0300"), Some(t));
        assert_eq!(parse_zoned("2014-06-25 07:30:00 -0430"), Some(t));
        assert_eq!(parse_zoned("forever"), None);
        assert_eq!(parse_zoned("999999999999999999-01-01 00:00:00 +0000"), None);
        assert_eq!(
            parse_zoned("2014-01-01 00:00:9223372036854775807 +0000"),
            None
        );
        assert!(
            parse_zoned("99999999-999999999-999999999 999999999:999999999:999999999 -9999")
                .is_some(),
            "extremes within the bound do not overflow"
        );
        assert_eq!(parse_zoned("2014-06-25 12:00:00 UTC"), None);
        assert_eq!(
            parse_zoned("2014-13-01 00:00:00 +0000"),
            parse_zoned("2015-01-01 00:00:00 +0000")
        );
    }

    #[test]
    fn month_arithmetic() {
        let jan31 = parse_zoned("2023-01-31 10:00:00 +0000").unwrap();
        assert_eq!(
            format_zoned(add_months(jan31, 1)),
            "2023-02-28 10:00:00 +0000"
        );
        let leap = parse_zoned("2024-01-31 10:00:00 +0000").unwrap();
        assert_eq!(
            format_zoned(add_months(leap, 1)),
            "2024-02-29 10:00:00 +0000"
        );
        let dec = parse_zoned("2026-12-15 00:00:00 +0000").unwrap();
        assert_eq!(
            format_zoned(add_months(dec, 1)),
            "2027-01-15 00:00:00 +0000"
        );
        for days in [-1_000_000, -1, 0, 1, 19_000, 2_000_000] {
            assert_eq!(
                days_from_civil(
                    civil_from_days(days).0,
                    civil_from_days(days).1,
                    civil_from_days(days).2
                ),
                days
            );
        }
    }
}

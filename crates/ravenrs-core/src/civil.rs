//! Civil dates: days since 1970-01-01 to year, month and day and back, in the proleptic
//! Gregorian calendar, with no time zone. One place for the conversion the document engines
//! (`ravenrs-deck`, `ravenrs-pdf`, `ravenrs-sheet`, `ravenrs-word`) need for the dates they read
//! and write, so none of them carries a date crate of its own.
//!
//! The arithmetic is Howard Hinnant's (`days_from_civil` / `civil_from_days`), done in `i128`, so
//! it is exact for every `i64` day and never overflows: a day count far past year 9999, as a
//! damaged file can hold, still names a date.
//!
//! ```
//! use ravenrs_core::civil;
//!
//! assert_eq!(civil::civil_from_days(0), (1970, 1, 1));
//! assert_eq!(civil::days_from_civil(2000, 2, 29), Some(11_016));
//! assert_eq!(civil::days_from_civil(2001, 2, 29), None);
//! assert_eq!(civil::weekday(0), 4); // 1970-01-01 was a Thursday
//! ```

/// Days in a 400-year Gregorian cycle, after which the calendar repeats.
const CYCLE: i128 = 146_097;

/// Days from 0000-03-01 to 1970-01-01.
const EPOCH: i128 = 719_468;

/// The year, month (1–12) and day (1–31) of a day counted from 1970-01-01, for any `i128` count.
pub fn civil_from_days_wide(days: i128) -> (i128, u32, u32) {
    let z = days + EPOCH;
    let era = z.div_euclid(CYCLE);
    let doe = z - era * CYCLE; // 0..146_096
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // 0..399
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // 0..365, from 1 March
    let mp = (5 * doy + 2) / 153; // 0..11, March first
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i128::from(month <= 2), month, day)
}

/// The year, month (1–12) and day (1–31) of a day counted from 1970-01-01. Exact for every `i64`;
/// a year past what an `i64` holds (from day counts near `i64::MIN` or `i64::MAX` it cannot
/// happen, but the type allows asking) is clamped.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let (year, month, day) = civil_from_days_wide(i128::from(days));
    (clamp(year), month, day)
}

/// Days from 1970-01-01 to a date, negative before it; `None` for a month or day the calendar
/// does not have (February 30, month 13) or a count past what an `i64` holds.
pub fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    let y = i128::from(year) - i128::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400; // 0..399
    let m = i128::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i128::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    i64::try_from(era * CYCLE + doe - EPOCH).ok()
}

/// The day of the week of a day counted from 1970-01-01: 0 is Sunday, 6 is Saturday.
pub fn weekday(days: i64) -> u32 {
    // 1970-01-01 was a Thursday.
    (i128::from(days) + 4).rem_euclid(7) as u32
}

/// Whether a year has 29 February.
pub fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// The days in a month of a year (28–31), or 0 for a month number that is not 1–12.
pub fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn clamp(year: i128) -> i64 {
    i64::try_from(year).unwrap_or(if year < 0 { i64::MIN } else { i64::MAX })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dates whose day count is known from outside this code (`date -u -d … +%s` / 86 400).
    const KNOWN: &[((i64, u32, u32), i64)] = &[
        ((1970, 1, 1), 0),
        ((1969, 12, 31), -1),
        ((2000, 2, 29), 11_016),
        ((2000, 3, 1), 11_017),
        ((1900, 3, 1), -25_508),
        ((1900, 2, 28), -25_509),
        ((1899, 12, 30), -25_569),
        ((1904, 1, 1), -24_107),
        ((1601, 1, 1), -134_774),
        ((1, 1, 1), -719_162),
        ((0, 3, 1), -719_468),
        ((9999, 12, 31), 2_932_896),
        ((2026, 11, 28), 20_785),
    ];

    #[test]
    fn known_dates_both_ways() {
        for &((y, m, d), days) in KNOWN {
            assert_eq!(days_from_civil(y, m, d), Some(days), "{y}-{m}-{d}");
            assert_eq!(civil_from_days(days), (y, m, d), "day {days}");
        }
    }

    #[test]
    fn every_day_of_eight_centuries_round_trips_in_order() {
        let mut last = civil_from_days(-150_000);
        for days in -149_999..150_000 {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), Some(days));
            assert!((y, m, d) > last, "day {days} comes after the one before");
            assert!(d >= 1 && d <= days_in_month(y, m));
            last = (y, m, d);
        }
    }

    #[test]
    fn the_extremes_name_a_date_without_panicking() {
        for days in [i64::MIN, i64::MIN + 1, -3_000_000, 3_000_000, i64::MAX - 1, i64::MAX] {
            let (y, m, d) = civil_from_days(days);
            assert!((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m), "day {days}");
            let _ = weekday(days);
        }
        // Day 3 000 000 is in year 10 183, still the proleptic calendar.
        assert_eq!(civil_from_days(3_000_000), (10_183, 9, 21));
        // A year whose count leaves i64 is refused, not wrapped.
        assert_eq!(days_from_civil(i64::MAX, 12, 31), None);
        assert_eq!(days_from_civil(i64::MIN, 1, 1), None);
    }

    #[test]
    fn impossible_dates_are_refused() {
        assert_eq!(days_from_civil(2001, 2, 29), None);
        assert_eq!(days_from_civil(1900, 2, 29), None);
        assert_eq!(days_from_civil(2026, 4, 31), None);
        assert_eq!(days_from_civil(2026, 13, 1), None);
        assert_eq!(days_from_civil(2026, 0, 1), None);
        assert_eq!(days_from_civil(2026, 1, 0), None);
    }

    #[test]
    fn weekdays_and_leap_years() {
        assert_eq!(weekday(0), 4); // Thursday
        assert_eq!(weekday(-1), 3); // Wednesday
        assert_eq!(weekday(20_785), 6); // 2026-11-28, a Saturday
        assert_eq!(weekday(-719_162), 1); // 0001-01-01, a Monday
        assert!(is_leap_year(2000) && is_leap_year(2024) && is_leap_year(-4) && is_leap_year(0));
        assert!(!is_leap_year(1900) && !is_leap_year(2100) && !is_leap_year(2026));
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2026, 13), 0);
    }
}

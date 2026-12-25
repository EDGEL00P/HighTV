//! Calendar-aware home greetings: local time of day plus holidays for
//! English-speaking countries (region: the IP country when located, else the
//! device locale country). Pure date math, like `home::date_text` — no
//! platform API.

use crate::home;

/// English-speaking countries whose national days the greeting knows.
const ENGLISH_COUNTRIES: &[&str] = &["US", "CA", "GB", "AU", "NZ", "IE", "ZA"];

/// Every greeting this module can return. The i18n table test checks that
/// each one has a `Strings` entry.
#[cfg(test)]
pub fn all_greetings() -> Vec<&'static str> {
    let mut greetings = vec![
        "Good morning",
        "Good afternoon",
        "Good evening",
        "Good night",
        "Happy New Year",
        "Happy New Year’s Eve",
        "Merry Christmas Eve",
        "Merry Christmas",
        "Happy Valentine’s Day",
        "Happy Easter",
    ];
    for key in [
        "Happy St. Patrick’s Day",
        "Happy Independence Day",
        "Happy Canada Day",
        "Happy Australia Day",
        "Happy Waitangi Day",
        "Happy Boxing Day",
        "Happy Day of Goodwill",
        "Happy Freedom Day",
        "Happy Heritage Day",
        "Happy Halloween",
        "Happy Thanksgiving",
    ] {
        if !greetings.contains(&key) {
            greetings.push(key);
        }
    }
    greetings
}

/// The home greeting for the local moment: a holiday greeting when today is
/// one for the device's region, otherwise the time of day. Morning starts at
/// midnight so 00:00 flips straight from "Good night" to "Good morning"; night
/// is only 22:00–23:59.
pub fn greeting(now: i64, utc_offset: i64, region: &str) -> &'static str {
    let days = (now + utc_offset).div_euclid(86_400);
    let (year, month, day) = home::civil_from_days(days);
    if let Some(holiday) = holiday_greeting(year, month, day, days, region) {
        return holiday;
    }
    let hour = (now + utc_offset).div_euclid(3600).rem_euclid(24);
    match hour {
        0..=11 => "Good morning",
        12..=16 => "Good afternoon",
        17..=21 => "Good evening",
        _ => "Good night",
    }
}

/// Holiday for a local calendar date. Only English-speaking regions get
/// national/observance greetings; universal dates (New Year, Christmas,
/// Valentine's, Easter) apply everywhere.
pub fn holiday_greeting(
    year: i64,
    month: i64,
    day: i64,
    days: i64,
    region: &str,
) -> Option<&'static str> {
    let region = region.trim();
    // Universal dates and Easter.
    let universal = match (month, day) {
        (1, 1) => Some("Happy New Year"),
        (2, 14) => Some("Happy Valentine’s Day"),
        (12, 24) => Some("Merry Christmas Eve"),
        (12, 25) => Some("Merry Christmas"),
        (12, 31) => Some("Happy New Year’s Eve"),
        _ => None,
    };
    if universal.is_some() {
        return universal;
    }
    if easter_month_day(year) == (month, day) {
        return Some("Happy Easter");
    }
    if !ENGLISH_COUNTRIES
        .iter()
        .any(|code| region.eq_ignore_ascii_case(code))
    {
        return None;
    }
    let in_region = |codes: &[&str]| codes.iter().any(|code| region.eq_ignore_ascii_case(code));

    if month == 10 && day == 31 && in_region(&["US", "CA", "GB", "AU", "NZ", "IE"]) {
        return Some("Happy Halloween");
    }
    if month == 3 && day == 17 && in_region(&["IE", "US", "CA", "GB", "AU", "NZ"]) {
        return Some("Happy St. Patrick’s Day");
    }
    if month == 12 && day == 26 {
        if in_region(&["ZA"]) {
            return Some("Happy Day of Goodwill");
        }
        return Some("Happy Boxing Day");
    }
    if month == 7 && day == 4 && in_region(&["US"]) {
        return Some("Happy Independence Day");
    }
    if month == 7 && day == 1 && in_region(&["CA"]) {
        return Some("Happy Canada Day");
    }
    if month == 1 && day == 26 && in_region(&["AU"]) {
        return Some("Happy Australia Day");
    }
    if month == 2 && day == 6 && in_region(&["NZ"]) {
        return Some("Happy Waitangi Day");
    }
    if month == 4 && day == 27 && in_region(&["ZA"]) {
        return Some("Happy Freedom Day");
    }
    if month == 9 && day == 24 && in_region(&["ZA"]) {
        return Some("Happy Heritage Day");
    }

    // Thanksgiving: fourth Thursday of November (US), second Monday of
    // October (Canada). Epoch day 0 is a Thursday: index 0=Thu … 4=Mon.
    if month == 11 && in_region(&["US"]) {
        let first = first_weekday_day(days, day, 0);
        if day == first + 21 {
            return Some("Happy Thanksgiving");
        }
    }
    if month == 10 && in_region(&["CA"]) {
        let first = first_weekday_day(days, day, 4);
        if day == first + 7 {
            return Some("Happy Thanksgiving");
        }
    }
    None
}

/// Day-of-month of the first `weekday` (0 = Thursday … 6 = Wednesday) in the
/// current month, given today's `days` and `day` of month.
fn first_weekday_day(days: i64, day: i64, weekday: i64) -> i64 {
    let month_start = days - (day - 1);
    1 + (weekday - month_start.rem_euclid(7)).rem_euclid(7)
}

/// Anonymous Gregorian computus: (month, day) of Easter Sunday for `year`.
fn easter_month_day(year: i64) -> (i64, i64) {
    let a = year.rem_euclid(19);
    let b = year.div_euclid(100);
    let c = year.rem_euclid(100);
    let d = b.div_euclid(4);
    let e = b.rem_euclid(4);
    let f = (b + 8).div_euclid(25);
    let g = (b - f + 1).div_euclid(3);
    let h = (19 * a + b - d - g + 15).rem_euclid(30);
    let i = c.div_euclid(4);
    let k = c.rem_euclid(4);
    let l = (32 + 2 * e + 2 * i - h - k).rem_euclid(7);
    let m = (a + 11 * h + 22 * l).div_euclid(451);
    let n = h + l - 7 * m + 114;
    (n.div_euclid(31), n.rem_euclid(31) + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Epoch seconds at 12:00 UTC for a date, so ±offset keeps the same local day.
    fn noon_utc(year: i64, month: i64, day: i64) -> i64 {
        epoch_day(year, month, day) * 86_400 + 12 * 3600
    }

    // Howard Hinnant's days_from_civil for the tests.
    fn epoch_day(year: i64, month: i64, day: i64) -> i64 {
        let y = if month <= 2 { year - 1 } else { year };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = if month > 2 { month - 3 } else { month + 9 };
        let doy = (153 * mp + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    #[test]
    fn midnight_flips_to_good_morning() {
        // 2026-12-20 (a non-holiday Sunday): 23:59 Good night, 00:00 Good morning.
        let day = epoch_day(2026, 12, 20);
        assert_eq!(greeting(day * 86_400 + 23 * 3600, 0, ""), "Good night");
        assert_eq!(greeting((day + 1) * 86_400, 0, ""), "Good morning");
        assert_eq!(
            greeting(day * 86_400 + 11 * 3600 + 59 * 60, 0, ""),
            "Good morning"
        );
        assert_eq!(greeting(day * 86_400 + 12 * 3600, 0, ""), "Good afternoon");
        assert_eq!(greeting(day * 86_400 + 17 * 3600, 0, ""), "Good evening");
    }

    #[test]
    fn holiday_greetings_follow_the_local_calendar_and_region() {
        // Christmas and New Year are universal.
        assert_eq!(greeting(noon_utc(2026, 12, 25), 0, ""), "Merry Christmas");
        assert_eq!(
            greeting(noon_utc(2026, 12, 31), 0, ""),
            "Happy New Year’s Eve"
        );
        assert_eq!(greeting(noon_utc(2027, 1, 1), 0, ""), "Happy New Year");
        // Local offset moves into the next calendar day.
        assert_eq!(
            greeting(noon_utc(2026, 12, 24) + 13 * 3600, 0, ""),
            "Merry Christmas"
        );
        // English-speaking national days; other regions do not match.
        assert_eq!(
            greeting(noon_utc(2026, 7, 4), 0, "us"),
            "Happy Independence Day"
        );
        assert_eq!(
            holiday_greeting(2026, 7, 4, epoch_day(2026, 7, 4), "DE"),
            None
        );
        assert_eq!(greeting(noon_utc(2026, 7, 1), 0, "CA"), "Happy Canada Day");
        assert_eq!(
            greeting(noon_utc(2026, 1, 26), 0, "AU"),
            "Happy Australia Day"
        );
        assert_eq!(
            greeting(noon_utc(2026, 2, 6), 0, "NZ"),
            "Happy Waitangi Day"
        );
        assert_eq!(
            greeting(noon_utc(2026, 3, 17), 0, "IE"),
            "Happy St. Patrick’s Day"
        );
        assert_eq!(
            greeting(noon_utc(2026, 12, 26), 0, "GB"),
            "Happy Boxing Day"
        );
        assert_eq!(
            greeting(noon_utc(2026, 12, 26), 0, "ZA"),
            "Happy Day of Goodwill"
        );
        assert_eq!(greeting(noon_utc(2026, 10, 3), 0, "DE"), "Good afternoon");
    }

    #[test]
    fn easter_and_thanksgiving_are_computed() {
        // Easter 2026 is Sunday 5 April (computed, not a fixed date).
        assert_eq!(greeting(noon_utc(2026, 4, 5), 0, ""), "Happy Easter");
        assert_eq!(greeting(noon_utc(2026, 4, 6), 0, ""), "Good afternoon");
        // US Thanksgiving 2026 is Thursday 26 November.
        assert_eq!(
            greeting(noon_utc(2026, 11, 26), 0, "US"),
            "Happy Thanksgiving"
        );
        assert_eq!(greeting(noon_utc(2026, 11, 26), 0, "GB"), "Good afternoon");
        // Canada Thanksgiving 2026 is Monday 12 October.
        assert_eq!(
            greeting(noon_utc(2026, 10, 12), 0, "CA"),
            "Happy Thanksgiving"
        );
    }

    #[test]
    fn every_returned_greeting_has_a_unique_key() {
        let keys = all_greetings();
        let mut unique = keys.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), keys.len());
    }
}

//! Calendar dates as `YYYY-MM-DD` strings (journal keys), UTC.

const MS_PER_DAY: u64 = 86_400_000;

pub fn is_leap_year(year: i32) -> bool { (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 }

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Epoch milliseconds to `YYYY-MM-DD`.
pub fn epoch_ms_to_date(epoch_ms: u64) -> String {
    let mut days = epoch_ms / MS_PER_DAY;
    let mut year = 1970i32;
    loop {
        let len = if is_leap_year(year) { 366 } else { 365 };
        if days < len {
            break;
        }
        days -= len;
        year += 1;
    }
    let mut month = 1u32;
    while days >= days_in_month(year, month) as u64 {
        days -= days_in_month(year, month) as u64;
        month += 1;
    }
    format!("{:04}-{:02}-{:02}", year, month, days + 1)
}

/// Three-letter weekday (1970-01-01 was a Thursday).
pub fn epoch_ms_to_weekday(epoch_ms: u64) -> &'static str {
    ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][((epoch_ms / MS_PER_DAY) % 7) as usize]
}

/// `YYYY-MM-DD` to epoch ms at midnight UTC. Rejects impossible dates and
/// years before 1970.
pub fn date_to_epoch_ms(date: &str) -> Option<u64> {
    let mut parts = date.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    let year: i32 = y.parse().ok()?;
    let month: u32 = m.parse().ok()?;
    let day: u32 = d.parse().ok()?;
    if year < 1970 || !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let mut days: u64 = (1970..year).map(|y| if is_leap_year(y) { 366 } else { 365 }).sum();
    days += (1..month).map(|m| days_in_month(year, m) as u64).sum::<u64>();
    days += (day - 1) as u64;
    Some(days * MS_PER_DAY)
}

pub fn weekday_of(date: &str) -> &'static str { date_to_epoch_ms(date).map(epoch_ms_to_weekday).unwrap_or("") }

/// The day before (stays put at 1970-01-01 or on an invalid date).
pub fn prev_day(date: &str) -> String {
    match date_to_epoch_ms(date) {
        Some(ms) if ms >= MS_PER_DAY => epoch_ms_to_date(ms - MS_PER_DAY),
        _ => date.to_string(),
    }
}

pub fn next_day(date: &str) -> String {
    match date_to_epoch_ms(date) {
        Some(ms) => epoch_ms_to_date(ms + MS_PER_DAY),
        None => date.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_and_back() {
        assert_eq!(epoch_ms_to_date(0), "1970-01-01");
        assert_eq!(epoch_ms_to_date(MS_PER_DAY), "1970-01-02");
        for date in ["2026-01-23", "2024-02-29", "2000-12-31", "2026-11-20"] {
            assert_eq!(epoch_ms_to_date(date_to_epoch_ms(date).unwrap()), date);
        }
        // 2026-11-20T00:00Z = 1795132800 s
        assert_eq!(date_to_epoch_ms("2026-11-20"), Some(1_795_132_800_000));
    }

    #[test]
    fn rejects_impossible_dates() {
        // Audit: 2026-02-31 was accepted (as 2026-03-03); years < 1970 became 1970.
        assert_eq!(date_to_epoch_ms("2026-02-31"), None);
        assert_eq!(date_to_epoch_ms("2025-02-29"), None);
        assert_eq!(date_to_epoch_ms("2026-04-31"), None);
        assert_eq!(date_to_epoch_ms("1969-12-31"), None);
        assert_eq!(date_to_epoch_ms("2026-13-01"), None);
        assert_eq!(date_to_epoch_ms("2026-1-01"), None);
        assert_eq!(date_to_epoch_ms("_index"), None);
        assert!(date_to_epoch_ms("2024-02-29").is_some());
    }

    #[test]
    fn day_navigation() {
        assert_eq!(next_day("2026-01-31"), "2026-02-01");
        assert_eq!(prev_day("2026-03-01"), "2026-02-28");
        assert_eq!(prev_day("2024-03-01"), "2024-02-29");
        assert_eq!(next_day("2026-12-31"), "2027-01-01");
        assert_eq!(prev_day("1970-01-01"), "1970-01-01");
    }

    #[test]
    fn weekdays() {
        assert_eq!(epoch_ms_to_weekday(0), "Thu");
        assert_eq!(weekday_of("2026-11-20"), "Fri");
        assert!(is_leap_year(2000) && !is_leap_year(1900));
    }
}

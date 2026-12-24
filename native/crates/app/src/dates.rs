//! Dates the way the web app writes them (`format-date.ts`).

use chrono::{DateTime, Datelike as _, Local, NaiveDate, Utc};

use crate::i18n::is_japanese;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn local(iso: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(iso)
        .ok()
        .map(|date| date.with_timezone(&Local))
}

pub fn day(date: NaiveDate, with_year: bool) -> String {
    let month = MONTHS[date.month0() as usize];
    match (is_japanese(), with_year) {
        (true, true) => format!("{}年{}月{}日", date.year(), date.month(), date.day()),
        (true, false) => format!("{}月{}日", date.month(), date.day()),
        (false, true) => format!("{month} {}, {}", date.day(), date.year()),
        (false, false) => format!("{month} {}", date.day()),
    }
}

/// The day at UTC, so that the app and the site name the same one.
fn utc(iso: &str) -> Option<NaiveDate> {
    let date = DateTime::parse_from_rfc3339(iso).ok()?;
    Some(date.with_timezone(&Utc).date_naive())
}

/// `Jan 1, 2027`; a dash for what is not a date.
pub fn full(iso: &str) -> String {
    utc(iso).map_or_else(|| "—".into(), |date| day(date, true))
}

/// `Jan 1`.
pub fn short(iso: &str) -> String {
    utc(iso).map_or_else(|| "—".into(), |date| day(date, false))
}

/// `Jan 1, 2027, 9:05 AM`.
pub fn stamp(iso: &str) -> String {
    local(iso).map_or_else(
        || "—".into(),
        |date| {
            if is_japanese() {
                date.format("%Y/%m/%d %-H:%M").to_string()
            } else {
                format!(
                    "{}, {}",
                    day(date.date_naive(), true),
                    date.format("%-I:%M %p")
                )
            }
        },
    )
}

/// `Jan 1, 09:05 AM` as the clocks in `timezone` show it.
pub fn moment_in(iso: Option<&str>, timezone: &str) -> String {
    let date = iso.and_then(|iso| DateTime::parse_from_rfc3339(iso).ok());
    let Some(date) = date else {
        return "—".into();
    };
    let Ok(timezone) = timezone.parse::<chrono_tz::Tz>() else {
        return iso.unwrap_or_default().to_string();
    };
    let date = date.with_timezone(&timezone);
    let clock = if is_japanese() { "%H:%M" } else { ", %I:%M %p" };
    let gap = if is_japanese() { " " } else { "" };
    format!(
        "{}{gap}{}",
        day(date.date_naive(), false),
        date.format(clock)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_in_english() {
        let date = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        assert_eq!(day(date, true), "Jan 1, 2027");
        assert_eq!(day(date, false), "Jan 1");
        assert_eq!(full("nonsense"), "—");
        assert_eq!(full("2027-01-13T23:30:00.000Z"), "Jan 13, 2027");
        assert_eq!(
            moment_in(Some("2027-01-01T00:05:00.000Z"), "Asia/Tokyo"),
            "Jan 1, 09:05 AM"
        );
        assert_eq!(moment_in(None, "Asia/Tokyo"), "—");
    }
}

//! Dates and sizes for people.
use alloc::{format, string::String};

/// Such as "24 December 2026, 14:03". It is the time in Greenwich.
pub fn date(seconds: i64) -> String {
    let (mut days, second) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Whatever a disk says, the loop below has to end soon.
    if !(-719_162..=2_932_896).contains(&days) {
        return "a date that makes no sense".into();
    }
    // 400 years always have the same number of days.
    let mut year = 1970 + days.div_euclid(146_097) * 400;
    days = days.rem_euclid(146_097);
    let leap = |year: i64| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    while days >= 365 + leap(year) as i64 {
        days -= 365 + leap(year) as i64;
        year += 1;
    }
    const MONTHS: [(&str, i64); 12] = [("January", 31), ("February", 28), ("March", 31), ("April", 30), ("May", 31), ("June", 30),
        ("July", 31), ("August", 31), ("September", 30), ("October", 31), ("November", 30), ("December", 31)];
    for (month, length) in MONTHS {
        let length = length + (month == "February" && leap(year)) as i64;
        if days < length {
            return format!("{} {month} {year}, {:02}:{:02}", days + 1, second / 3600, second / 60 % 60);
        }
        days -= length;
    }
    unreachable!("a year has twelve months")
}

/// The seconds since 1970 at a time in Greenwich, which `date` shows. None if there is no such time.
pub fn seconds(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Option<i64> {
    let (y, leap) = (year as i64, year % 4 == 0 && (year % 100 != 0 || year % 400 == 0));
    let lengths = [31, 28 + leap as u8, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let length = *lengths.get((month as usize).checked_sub(1)?)?;
    if y < 1970 || !(1..=length).contains(&day) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let years = (y - 1970) * 365 + (y - 1969) / 4 - (y - 1901) / 100 + (y - 1601) / 400;
    let days = years + lengths[..month as usize - 1].iter().map(|n| *n as i64).sum::<i64>() + day as i64 - 1;
    Some(days * 86_400 + hour as i64 * 3600 + minute as i64 * 60 + second as i64)
}

/// Such as "12 KB".
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    let mut unit = 1024u64;
    for (i, name) in UNITS.iter().enumerate() {
        // The next one would be 0 of them. The last has no next one.
        if bytes < 1000 * (unit / 1024) && i == 0 {
            break;
        }
        if i + 1 == UNITS.len() || bytes / unit < 1000 {
            let tenths = (bytes % unit) as u128 * 10 / unit as u128;
            return if bytes / unit < 10 { format!("{}.{tenths} {name}", bytes / unit) } else { format!("{} {name}", bytes / unit) };
        }
        unit *= 1024;
    }
    format!("{bytes} byte{}", if bytes == 1 { "" } else { "s" })
}

// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `guestproperty get`, `enumerate` and `wait` output.

use crate::error::{CliError, ExitCode, Piece, Stream};

/// One guest property as returned by EnumerateGuestProperties.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestPropEntry {
    pub name: String,
    pub value: String,
    /// Nanoseconds since the Unix epoch.
    pub timestamp: i64,
    pub flags: String,
}

/// Presentation switches of `guestproperty enumerate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnumFormat {
    pub sort: bool,
    /// False with `--old-format`.
    pub new_style: bool,
    pub timestamp: bool,
    /// False with `--relative`.
    pub abs_time: bool,
    pub flags: bool,
}

impl Default for EnumFormat {
    fn default() -> Self {
        EnumFormat {
            sort: true,
            new_style: true,
            timestamp: true,
            abs_time: true,
            flags: true,
        }
    }
}

/// `guestproperty get`. An empty value means the property is not set.
pub fn get_text(value: &str, timestamp: i64, flags: &str, verbose: bool) -> String {
    if value.is_empty() {
        return "No value set!\n".to_string();
    }
    let mut s = format!("Value: {value}\n");
    if verbose {
        s.push_str(&format!("Timestamp: {timestamp}\nFlags: {flags}\n"));
    }
    s
}

const NS_SEC: i64 = 1_000_000_000;
const NS_MIN: u64 = 60 * NS_SEC as u64;
const NS_HOUR: u64 = 60 * NS_MIN;
const NS_DAY: u64 = 24 * NS_HOUR;
const NS_WEEK: u64 = 7 * NS_DAY;

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// RTTimeToStringEx(RTTimeExplode(ns), 3): `YYYY-MM-DDTHH:MM:SS.fffZ` in UTC.
pub fn format_timestamp(ns: i64) -> String {
    let secs = ns.div_euclid(NS_SEC);
    let nano = ns.rem_euclid(NS_SEC);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        y,
        m,
        d,
        sod / 3600,
        (sod / 60) % 60,
        sod % 60,
        nano / 1_000_000
    )
}

/// RTTimeFormatDurationEx with three fraction digits (ISO 8601 duration).
pub fn format_duration(ns: i64) -> String {
    if ns == 0 {
        return "PT0S".to_string();
    }
    let mut s = String::new();
    if ns < 0 {
        s.push('-');
    }
    let mut n = ns.unsigned_abs();
    s.push('P');
    let post_p = s.len();
    if n >= NS_WEEK {
        s.push_str(&format!("{}W", n / NS_WEEK));
        n %= NS_WEEK;
    }
    if n >= NS_DAY {
        s.push_str(&format!("{}D", n / NS_DAY));
        n %= NS_DAY;
    }
    s.push('T');
    if n >= NS_HOUR || s.len() > post_p + 1 {
        s.push_str(&format!("{}H", n / NS_HOUR));
        n %= NS_HOUR;
    }
    if n >= NS_MIN || s.len() > post_p + 1 {
        s.push_str(&format!("{}M", n / NS_MIN));
        n %= NS_MIN;
    }
    let sec = n / NS_SEC as u64;
    let frac = (n % NS_SEC as u64) / 1_000_000;
    s.push_str(&format!("{sec}.{frac:03}S"));
    s
}

fn utf16_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// `guestproperty enumerate`. `now_ns` is only used for `--relative`.
pub fn enumerate_text(entries: &[GuestPropEntry], fmt: &EnumFormat, now_ns: i64) -> String {
    if entries.is_empty() {
        return "No properties found.\n".to_string();
    }
    let mut order: Vec<usize> = (0..entries.len()).collect();
    if fmt.sort {
        order.sort_by(|&a, &b| utf16_cmp(&entries[a].name, &entries[b].name));
    }

    let mut out = String::new();
    if !fmt.new_style {
        for &i in &order {
            let e = &entries[i];
            out.push_str(&format!(
                "Name: {}, value: {}, timestamp: {}, flags: {}\n",
                e.name, e.value, e.timestamp, e.flags
            ));
        }
        return out;
    }

    let max_name = entries
        .iter()
        .map(|e| e.name.encode_utf16().count())
        .max()
        .unwrap_or(0)
        .clamp(1, 48);
    let max_value = entries
        .iter()
        .map(|e| e.value.encode_utf16().count())
        .max()
        .unwrap_or(0)
        .clamp(1, 28);

    for &i in &order {
        let e = &entries[i];
        let time = if fmt.timestamp {
            let t = if fmt.abs_time {
                format_timestamp(e.timestamp)
            } else {
                format_duration(now_ns - e.timestamp)
            };
            format!("@ {t}")
        } else {
            String::new()
        };
        let flags = if fmt.flags { e.flags.as_str() } else { "" };

        let pad = max_name.saturating_sub(e.name.chars().count());
        let line = format!("{}{} = '{}'", e.name, " ".repeat(pad), e.value);
        out.push_str(&line);
        if fmt.timestamp || !flags.is_empty() {
            let width = max_name + max_value + 6;
            let val_pad = if line.len() < width {
                width - line.len()
            } else {
                1
            };
            out.push_str(&" ".repeat(val_pad));
            out.push_str(&time);
            if !flags.is_empty() {
                out.push(' ');
            }
            out.push_str(flags);
        }
        out.push('\n');
    }
    out
}

/// One `guestproperty wait` notification line.
pub fn wait_event_text(name: &str, value: &str, flags: &str, deleted: bool) -> String {
    if deleted {
        format!("Property {name} was deleted\n")
    } else {
        format!("Name: {name}, value: {value}, flags: {flags}\n")
    }
}

/// `guestproperty wait` timing out: the error line and the exit code
/// (syntax error with `--fail-on-timeout`, success otherwise).
pub fn wait_timeout(fail_on_timeout: bool) -> CliError {
    let code = if fail_on_timeout {
        ExitCode::Syntax
    } else {
        ExitCode::Success
    };
    CliError::new(code).push(
        Stream::Stderr,
        Piece::Error("Time out or interruption while waiting for a notification.".to_string()),
    )
}

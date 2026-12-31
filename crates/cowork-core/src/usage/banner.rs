//! Reading what Claude Code prints about its limits.
//!
//! Reset times are prose, in local time. They are parsed conservatively and the parse
//! is allowed to fail: a window with no known reset is a legitimate state, and
//! inventing a clock time would be worse than admitting to not having one.

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, TimeZone};

/// The two window ids the Claude provider declares.
pub const SESSION: &str = "session";
pub const WEEK: &str = "week";

/// CSI, OSC and the two-byte escapes, out; every run of whitespace, including the
/// carriage returns a redraw is made of, collapsed to one space; lowercased.
///
/// One function for all of it because the three steps are only correct together:
/// stripping without collapsing leaves a banner split by a `\r\n` in the middle
/// of its own sentence, which is the shape the naive version missed.
pub fn normalise(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            // CSI: parameters and intermediates, then one final byte.
            Some('[') => {
                for c in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        break;
                    }
                }
            }
            // OSC: runs to BEL or ST (ESC \).
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' {
                        if chars.peek() == Some(&'\\') {
                            chars.next();
                        }
                        break;
                    }
                }
            }
            // Anything else is a two-byte escape and the second byte goes with it.
            _ => {}
        }
    }
    let mut collapsed = String::with_capacity(out.len());
    let mut space = false;
    for c in out.chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space && !collapsed.is_empty() {
            collapsed.push(' ');
        }
        space = false;
        for l in c.to_lowercase() {
            collapsed.push(l);
        }
    }
    collapsed
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// Prose to an instant, or nothing.
///
/// Local time throughout, and that is correct by construction rather than by
/// luck: the process printing the prose is a child of this one, so its idea of
/// "4pm" is this machine's. The parenthesised zone Claude Code appends is
/// therefore redundant and is ignored rather than half-understood.
///
/// Two forms are accepted and everything else is refused: `"aug 27, 4pm"` and a
/// bare clock time. A year is printed only around the turn of one, `"jan 4, 2027, 8am"`,
/// and is chosen as the one that puts the answer nearest to `now` whether it is or not —
/// a window resets within days, never within months, so "nearest" cannot pick wrong for
/// a real reset.
pub fn resolve_reset(now: DateTime<Local>, text: &str) -> Option<i64> {
    let t = text.trim();
    if let Some((month, day, rest)) = month_day(t) {
        let time = clock(after_year(rest))?;
        // Try this year and its neighbours, and take whichever lands closest.
        return (-1..=1)
            .filter_map(|off| {
                let d = NaiveDate::from_ymd_opt(now.year() + off, month, day)?;
                at_local(now, d.and_time(time))
            })
            .min_by_key(|ms| (ms - now.timestamp_millis()).abs());
    }
    let time = clock(t)?;
    // A bare clock time is the next time that clock reads it — including today,
    // if it has not passed yet.
    let today = at_local(now, now.date_naive().and_time(time))?;
    if today > now.timestamp_millis() {
        return Some(today);
    }
    at_local(now, (now.date_naive() + chrono::Duration::days(1)).and_time(time))
}

/// A naive local time to epoch ms. `earliest()` rather than `single()`: an hour
/// that happens twice on a DST fall-back is not a reason to lose the reset time,
/// and the earlier of the two is the safer answer for "when can I work again".
fn at_local(now: DateTime<Local>, naive: chrono::NaiveDateTime) -> Option<i64> {
    let _ = now;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| dt.timestamp_millis())
}

fn month_day(t: &str) -> Option<(u32, u32, &str)> {
    let (m, rest) = MONTHS
        .iter()
        .enumerate()
        .find_map(|(i, m)| t.strip_prefix(m).map(|r| (i as u32 + 1, r)))?;
    // "aug 27, 4pm" and "august 27, 4pm" both arrive here; the tail of a long
    // month name is letters, so skip them.
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let rest = rest.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let day: u32 = digits.parse().ok()?;
    if !(1..=31).contains(&day) {
        return None;
    }
    let rest = rest[digits.len()..].trim_start().trim_start_matches(',').trim_start();
    Some((m, day, rest))
}

/// What follows a year and its comma, or all of it where there is none.
fn after_year(t: &str) -> &str {
    match t.split_once(',') {
        Some((year, rest)) if year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => t,
    }
}

/// `4pm`, `4:30pm`, `16:00`. Anything else is refused.
fn clock(t: &str) -> Option<NaiveTime> {
    let t = t.trim();
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let mut hour: u32 = digits.parse().ok()?;
    let rest = &t[digits.len()..];
    let (minute, rest) = match rest.strip_prefix(':') {
        Some(after) => {
            let m: String = after.chars().take(2).filter(|c| c.is_ascii_digit()).collect();
            if m.len() != 2 {
                return None;
            }
            (m.parse::<u32>().ok()?, &after[2..])
        }
        None => (0, rest),
    };
    let rest = rest.trim_start();
    if rest.strip_prefix("pm").is_some() {
        if hour == 12 {
            // 12pm is noon.
        } else if hour < 12 {
            hour += 12;
        } else {
            return None;
        }
    } else if rest.starts_with("am") {
        if hour == 12 {
            hour = 0;
        } else if hour > 12 {
            return None;
        }
    } else if !(rest.is_empty() || rest.starts_with(' ') || rest.starts_with('(')) {
        // A 24-hour clock is only accepted when nothing unrecognised follows it,
        // so "4 sessions" cannot become 04:00.
        return None;
    }
    NaiveTime::from_hms_opt(hour, minute, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same words, whole and broken by the redraw that drew them.
    #[test]
    fn a_redraw_reads_as_the_words_it_drew() {
        let plain = "You've used 23% of your 5-hour limit · resets 4pm";
        let redrawn = "\u{1b}[2K\rYou've used \u{1b}[1m23%\u{1b}[0m of your 5-hour limit ·\r\n  resets 4pm\u{1b}[K";
        assert_eq!(normalise(redrawn).trim(), normalise(plain));
    }

    fn now() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 8, 27, 13, 30, 0).earliest().unwrap()
    }

    #[test]
    fn a_clock_time_resolves_to_its_next_occurrence() {
        let at = resolve_reset(now(), "4pm").unwrap();
        let want = Local.with_ymd_and_hms(2026, 8, 27, 16, 0, 0).earliest().unwrap();
        assert_eq!(at, want.timestamp_millis());
    }

    #[test]
    fn a_clock_time_already_past_today_lands_tomorrow() {
        let at = resolve_reset(now(), "9am").unwrap();
        let want = Local.with_ymd_and_hms(2026, 8, 28, 9, 0, 0).earliest().unwrap();
        assert_eq!(at, want.timestamp_millis());
    }

    #[test]
    fn a_dated_reset_resolves_with_the_year_nobody_printed() {
        let at = resolve_reset(now(), "sep 1, 8am (europe/minsk)").unwrap();
        let want = Local.with_ymd_and_hms(2026, 9, 1, 8, 0, 0).earliest().unwrap();
        assert_eq!(at, want.timestamp_millis());
    }

    /// A reset printed in the last days of December for a window that lands in
    /// January: the nearest year is the next one, not this one.
    #[test]
    fn a_dated_reset_across_the_new_year_picks_the_near_side() {
        let dec = Local.with_ymd_and_hms(2026, 12, 30, 22, 0, 0).earliest().unwrap();
        let want = Local.with_ymd_and_hms(2027, 1, 2, 9, 0, 0).earliest().unwrap();
        for text in ["jan 2, 9am", "jan 2, 2027, 9am (europe/minsk)"] {
            assert_eq!(resolve_reset(dec, text), Some(want.timestamp_millis()), "{text}");
        }
    }

    #[test]
    fn a_24_hour_clock_works_and_a_number_of_something_else_does_not() {
        let at = resolve_reset(now(), "19:00").unwrap();
        let want = Local.with_ymd_and_hms(2026, 8, 27, 19, 0, 0).earliest().unwrap();
        assert_eq!(at, want.timestamp_millis());
        assert_eq!(resolve_reset(now(), "4 sessions from now"), None);
    }

    /// The case that must fail rather than guess. A window known to be spent with
    /// no known reset is a legitimate state.
    #[test]
    fn prose_that_is_not_a_time_resolves_to_nothing() {
        for text in ["in a while", "later today", "tomorrow morning", "wed 9am", ""] {
            assert_eq!(resolve_reset(now(), text), None, "{text}");
        }
    }

    #[test]
    fn noon_and_midnight_are_not_off_by_twelve_hours() {
        let at = resolve_reset(now(), "12am").unwrap();
        let want = Local.with_ymd_and_hms(2026, 8, 28, 0, 0, 0).earliest().unwrap();
        assert_eq!(at, want.timestamp_millis());
        let noon = resolve_reset(
            Local.with_ymd_and_hms(2026, 8, 27, 9, 0, 0).earliest().unwrap(),
            "12pm",
        )
        .unwrap();
        let want = Local.with_ymd_and_hms(2026, 8, 27, 12, 0, 0).earliest().unwrap();
        assert_eq!(noon, want.timestamp_millis());
    }
}

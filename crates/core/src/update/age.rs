//! How old the running PenDevo is (roadmap 36.4). The release day is built into the exe: the
//! release script sets `PENDEVO_RELEASE_DATE` (`YYYY-MM-DD`) for the build, and a build
//! without it (a developer's build) has no day and never counts as old.
//!
//! More than six months after its release day, PenDevo shows one line asking to check for
//! updates (Projects, screen 1.1q), and `pendevo version` and `pendevo update --check` say
//! so, but only while there may be something to update to: not when a newer release is
//! already known (the update UI shows it), and not for 30 days after a check found that this
//! PenDevo is the newest. Nothing is downloaded by itself.

use time::{Date, Month, OffsetDateTime};

/// A PenDevo counts as old this many calendar months after its release day.
pub const OLD_AFTER_MONTHS: u8 = 6;

/// How long Hide for 30 days hides the notice, in milliseconds.
pub const HIDE_FOR_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// How long a check that found this PenDevo to be the newest keeps the notice away, in
/// milliseconds.
pub const UP_TO_DATE_FOR_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// Returns whether a check found this PenDevo to be the newest release within the last
/// [`UP_TO_DATE_FOR_MS`] (a check "in the future", after the clock went back, counts).
///
/// * `up_to_date_checked_ms` - when a check last found nothing newer, milliseconds since
///   1970; `None` when none did.
/// * `now_ms` - the time now, milliseconds since 1970.
pub fn checked_up_to_date(up_to_date_checked_ms: Option<u64>, now_ms: u64) -> bool {
    up_to_date_checked_ms.is_some_and(|at| now_ms.saturating_sub(at) < UP_TO_DATE_FOR_MS)
}

/// The release day built into this exe, `YYYY-MM-DD`.
///
/// Returns the day, or `None` in a build without one (or with one PenDevo cannot read).
pub fn release_date() -> Option<&'static str> {
    let date = crate::RELEASE_DATE?;
    parse_date(date).map(|_| date)
}

/// How old a PenDevo build is, against a given clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildAge {
    /// The release day, `YYYY-MM-DD`.
    pub release_date: String,
    /// The release day as people read it, for example "3 Jun 2026".
    pub day: String,
    /// More than [`OLD_AFTER_MONTHS`] months have passed since the release day.
    pub old: bool,
}

impl BuildAge {
    /// Works out the age of a build released on a day.
    ///
    /// * `release_date` - the release day, `YYYY-MM-DD`; `None` for a build without one.
    /// * `now_ms` - the time now, milliseconds since 1970.
    ///
    /// Returns the age, or `None` when the day is missing or cannot be read.
    pub fn at(release_date: Option<&str>, now_ms: u64) -> Option<BuildAge> {
        let text = release_date?;
        let released = parse_date(text)?;
        Some(BuildAge {
            release_date: text.to_owned(),
            day: day_text(released),
            old: is_old(released, today(now_ms)),
        })
    }

    /// Returns the line the Projects page shows for an old build (screen 1.1q).
    pub fn notice(&self) -> String {
        format!(
            "This PenDevo is from {}, over {OLD_AFTER_MONTHS} months old. Update to get new builds and fixes.",
            self.day
        )
    }

    /// Returns whether this build asks to be updated: it is old, no newer release is known
    /// (the update UI shows one already), and no check found it to be the newest in the last
    /// 30 days.
    ///
    /// * `newer_known` - the last check found a newer release.
    /// * `up_to_date_checked_ms` - when a check last found nothing newer, milliseconds since
    ///   1970.
    /// * `now_ms` - the time now, milliseconds since 1970.
    pub fn asks_to_update(
        &self,
        newer_known: bool,
        up_to_date_checked_ms: Option<u64>,
        now_ms: u64,
    ) -> bool {
        self.old && !newer_known && !checked_up_to_date(up_to_date_checked_ms, now_ms)
    }

    /// Returns the sentence the `pendevo` command adds about the age: "This PenDevo is from
    /// 3 Jun 2026." or, when it is old and no check found it to be the newest lately, "This
    /// PenDevo is from 3 Jun 2026, over 6 months old."
    ///
    /// * `up_to_date` - a check found this PenDevo to be the newest in the last 30 days.
    pub fn sentence(&self, up_to_date: bool) -> String {
        if self.old && !up_to_date {
            format!(
                "This PenDevo is from {}, over {OLD_AFTER_MONTHS} months old.",
                self.day
            )
        } else {
            format!("This PenDevo is from {}.", self.day)
        }
    }
}

/// What the update check knows that decides whether an old build asks to be updated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CheckKnowledge {
    /// The last check found a newer release (one the user did not skip).
    pub newer_known: bool,
    /// When a check last found this PenDevo to be the newest, milliseconds since 1970.
    pub up_to_date_checked_ms: Option<u64>,
}

/// Returns whether the Projects page shows the old build notice: the build asks to be
/// updated ([`BuildAge::asks_to_update`]) and the notice was not hidden for 30 days (or
/// those days are over).
///
/// * `release_date` - the release day, `YYYY-MM-DD`; `None` for a build without one.
/// * `hidden_until_ms` - when Hide for 30 days ends, milliseconds since 1970.
/// * `known` - what the update check found.
/// * `now_ms` - the time now, milliseconds since 1970.
pub fn notice_shown(
    release_date: Option<&str>,
    hidden_until_ms: Option<u64>,
    known: CheckKnowledge,
    now_ms: u64,
) -> bool {
    let asks = BuildAge::at(release_date, now_ms).is_some_and(|age| {
        age.asks_to_update(known.newer_known, known.up_to_date_checked_ms, now_ms)
    });
    asks && hidden_until_ms.is_none_or(|until| now_ms >= until)
}

/// Returns whether a build released on one day is old on another: more than
/// [`OLD_AFTER_MONTHS`] calendar months later (12 May is old from 13 Nov on).
///
/// * `released` - the release day.
/// * `today` - the day now.
fn is_old(released: Date, today: Date) -> bool {
    today > add_months(released, OLD_AFTER_MONTHS)
}

/// Adds calendar months to a day; a day the later month does not have becomes its last day
/// (31 Aug plus 6 months is 28 or 29 Feb).
///
/// * `date` - the day.
/// * `months` - the months to add, up to 12.
fn add_months(date: Date, months: u8) -> Date {
    let index = u8::from(date.month()) - 1 + months;
    let year = date.year() + i32::from(index / 12);
    let month = Month::try_from(index % 12 + 1).unwrap_or(Month::December);
    let day = date.day().min(time::util::days_in_month(month, year));
    Date::from_calendar_date(year, month, day).unwrap_or(date)
}

/// Returns the day (UTC) of a time.
///
/// * `now_ms` - milliseconds since 1970.
fn today(now_ms: u64) -> Date {
    let seconds = i64::try_from(now_ms / 1000).unwrap_or(i64::MAX);
    OffsetDateTime::from_unix_timestamp(seconds)
        .map(OffsetDateTime::date)
        .unwrap_or(Date::MAX)
}

/// Reads a day written `YYYY-MM-DD`.
///
/// * `text` - the day.
///
/// Returns the day, or `None` when it is not a real day in that form.
fn parse_date(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(3, '-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u8 = parts.next()?.parse().ok()?;
    let day: u8 = parts.next()?.parse().ok()?;
    let month = Month::try_from(month).ok()?;
    Date::from_calendar_date(year, month, day).ok()
}

/// Returns a day as "3 Jun 2026", as the CA's last day is written (design updates AX).
///
/// * `date` - the day.
fn day_text(date: Date) -> String {
    let midnight = date.midnight().assume_utc().unix_timestamp();
    crate::certs::day_text(midnight)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Milliseconds since 1970 at noon UTC of a day.
    fn noon(year: i32, month: u8, day: u8) -> u64 {
        let month = Month::try_from(month).unwrap();
        let date = Date::from_calendar_date(year, month, day).unwrap();
        let seconds = date.midnight().assume_utc().unix_timestamp() + 12 * 3600;
        u64::try_from(seconds).unwrap() * 1000
    }

    #[test]
    fn five_months_is_not_old_and_seven_months_is() {
        let released = Some("2026-06-03");
        let five = BuildAge::at(released, noon(2026, 11, 3)).unwrap();
        assert!(!five.old);
        assert_eq!(five.day, "3 Jun 2026");
        assert_eq!(five.sentence(false), "This PenDevo is from 3 Jun 2026.");
        let seven = BuildAge::at(released, noon(2027, 1, 3)).unwrap();
        assert!(seven.old);
        assert_eq!(
            seven.notice(),
            "This PenDevo is from 3 Jun 2026, over 6 months old. Update to get new builds and fixes."
        );
        assert_eq!(
            seven.sentence(false),
            "This PenDevo is from 3 Jun 2026, over 6 months old."
        );
        assert_eq!(seven.sentence(true), "This PenDevo is from 3 Jun 2026.");
        let nothing = CheckKnowledge::default();
        assert!(!notice_shown(released, None, nothing, noon(2026, 11, 3)));
        assert!(notice_shown(released, None, nothing, noon(2027, 1, 3)));
    }

    #[test]
    fn old_starts_the_day_after_six_calendar_months() {
        let released = Some("2026-05-12");
        assert!(!BuildAge::at(released, noon(2026, 11, 12)).unwrap().old);
        assert!(BuildAge::at(released, noon(2026, 11, 13)).unwrap().old);
        // 31 Aug plus six months is the last day of February.
        let end_of_month = Some("2026-08-31");
        assert!(!BuildAge::at(end_of_month, noon(2027, 2, 28)).unwrap().old);
        assert!(BuildAge::at(end_of_month, noon(2027, 3, 1)).unwrap().old);
    }

    #[test]
    fn hidden_for_30_days_comes_back_after_them() {
        let released = Some("2026-01-10");
        let now = noon(2026, 12, 1);
        let nothing = CheckKnowledge::default();
        assert!(notice_shown(released, None, nothing, now));
        let until = now + HIDE_FOR_MS;
        assert!(!notice_shown(released, Some(until), nothing, now));
        assert!(!notice_shown(released, Some(until), nothing, until - 1));
        assert!(notice_shown(released, Some(until), nothing, until));
    }

    #[test]
    fn a_check_that_found_the_newest_keeps_the_notice_away_for_30_days() {
        let released = Some("2026-01-10");
        let now = noon(2026, 12, 1);
        let day = 24 * 60 * 60 * 1000;
        let checked = |at_ms: u64| CheckKnowledge {
            newer_known: false,
            up_to_date_checked_ms: Some(at_ms),
        };
        // Checked today, or 29 days ago: no notice, nothing to update to.
        assert!(!notice_shown(released, None, checked(now), now));
        assert!(!notice_shown(released, None, checked(now - 29 * day), now));
        // Checked 30 days ago or more: the notice again.
        assert!(notice_shown(released, None, checked(now - 30 * day), now));
        assert!(notice_shown(released, None, checked(now - 90 * day), now));
        // A check "in the future" (the clock went back) still counts.
        assert!(!notice_shown(released, None, checked(now + day), now));
        // The answer says nothing about a build that is not old.
        assert!(!notice_shown(
            Some("2026-10-01"),
            None,
            checked(now - 90 * day),
            now
        ));
        let age = BuildAge::at(released, now).unwrap();
        assert!(!age.asks_to_update(false, Some(now - day), now));
        assert!(age.asks_to_update(false, Some(now - 31 * day), now));
    }

    #[test]
    fn a_known_newer_release_makes_the_notice_unneeded() {
        let released = Some("2026-01-10");
        let now = noon(2026, 12, 1);
        let newer = CheckKnowledge {
            newer_known: true,
            up_to_date_checked_ms: None,
        };
        assert!(!notice_shown(released, None, newer, now));
        let age = BuildAge::at(released, now).unwrap();
        assert!(age.old);
        assert!(!age.asks_to_update(true, None, now));
        assert!(age.asks_to_update(false, None, now));
    }

    #[test]
    fn a_build_without_a_day_is_never_old() {
        assert_eq!(BuildAge::at(None, noon(2040, 1, 1)), None);
        assert_eq!(BuildAge::at(Some(""), noon(2040, 1, 1)), None);
        assert_eq!(BuildAge::at(Some("2026-02-30"), noon(2040, 1, 1)), None);
        assert_eq!(BuildAge::at(Some("yesterday"), noon(2040, 1, 1)), None);
        assert!(!notice_shown(
            None,
            None,
            CheckKnowledge::default(),
            noon(2040, 1, 1)
        ));
    }
}

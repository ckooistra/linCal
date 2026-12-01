//! Where things go in the views: the month's week rows, bands for
//! events over several days, lanes for overlapping events, and text cut to
//! a width. Plain functions of the events and dates, with no drawing and no
//! terminal, so each rule is tested on its own.

use calendar_core::{EventTiming, Occurrence};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Weekday};
use chrono_tz::Tz;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Columns `text` takes in a terminal.
pub fn width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// `text` cut to `max` columns, ending with `…` when cut. Wide
/// characters (CJK, emoji) are never split.
pub fn fit(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > max - 1 {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

/// The first day of the week holding `day`.
pub fn week_start_of(day: NaiveDate, start: Weekday) -> NaiveDate {
    let back = (7 + day.weekday().num_days_from_monday() - start.num_days_from_monday()) % 7;
    day - Duration::days(i64::from(back))
}

/// The first day of each week row the month of `day` needs: 4 to 6.
pub fn month_weeks(day: NaiveDate, start: Weekday) -> Vec<NaiveDate> {
    let first = day.with_day(1).unwrap_or(day);
    let next_month = first
        .checked_add_months(chrono::Months::new(1))
        .unwrap_or(first + Duration::days(31));
    let mut weeks = Vec::new();
    let mut week = week_start_of(first, start);
    while week < next_month {
        weeks.push(week);
        week += Duration::days(7);
    }
    weeks
}

/// The occurrence's start and end in local time; an all-day event runs
/// from the midnight starting its first day to the one ending its last.
pub fn local_span(o: &Occurrence, tz: &Tz) -> (NaiveDateTime, NaiveDateTime) {
    if let EventTiming::AllDay {
        start_date,
        end_date,
    } = o.timing
    {
        let midnight = |d: NaiveDate| d.and_hms_opt(0, 0, 0).unwrap_or_default();
        return (midnight(start_date), midnight(end_date.max(start_date)));
    }
    let bounds = o.timing.bounds(tz);
    (
        bounds.start.with_timezone(tz).naive_local(),
        bounds.end.with_timezone(tz).naive_local(),
    )
}

/// Drawn as a band (the month's bands, the all-day row) rather than at
/// its time: all-day events, and timed ones of a day or longer.
pub fn is_band(o: &Occurrence, tz: &Tz) -> bool {
    if matches!(o.timing, EventTiming::AllDay { .. }) {
        return true;
    }
    let (start, end) = local_span(o, tz);
    end - start >= Duration::hours(24)
}

/// The first and last day the occurrence touches.
pub fn days_of(o: &Occurrence, tz: &Tz) -> (NaiveDate, NaiveDate) {
    let (start, end) = local_span(o, tz);
    let last = if end > start {
        (end - Duration::nanoseconds(1)).date()
    } else {
        start.date()
    };
    (start.date(), last.max(start.date()))
}

/// "day 2 of 7" for an event over several days, on `day`.
pub fn day_position(o: &Occurrence, day: NaiveDate, tz: &Tz) -> Option<(i64, i64)> {
    if !is_band(o, tz) {
        return None;
    }
    let (first, last) = days_of(o, tz);
    let total = (last - first).num_days() + 1;
    (total > 1 && first <= day && day <= last).then(|| ((day - first).num_days() + 1, total))
}

/// A band's part in one row of days.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment<'a> {
    pub event: &'a Occurrence,
    /// First and last column (day) of the row it covers.
    pub first: usize,
    pub last: usize,
    /// It started before this row, or goes on after it.
    pub before: bool,
    pub after: bool,
    /// Which line of the row's bands.
    pub lane: usize,
}

/// The bands of `events` in the `days` days from `start`, each on a lane
/// where it doesn't collide with another, and how many lanes are used.
/// Longer bands get the upper lanes, as in most calendars.
pub fn segments<'a>(
    events: &'a [Occurrence],
    start: NaiveDate,
    days: usize,
    tz: &Tz,
) -> (Vec<Segment<'a>>, usize) {
    let end = start + Duration::days(days as i64 - 1);
    let mut found: Vec<Segment> = events
        .iter()
        .filter(|o| is_band(o, tz))
        .filter_map(|o| {
            let (first, last) = days_of(o, tz);
            if last < start || first > end {
                return None;
            }
            Some(Segment {
                event: o,
                first: (first.max(start) - start).num_days() as usize,
                last: (last.min(end) - start).num_days() as usize,
                before: first < start,
                after: last > end,
                lane: 0,
            })
        })
        .collect();
    found.sort_by(|a, b| {
        (
            a.first,
            b.last - b.first,
            local_span(a.event, tz).0,
            &a.event.title,
        )
            .cmp(&(
                b.first,
                a.last - a.first,
                local_span(b.event, tz).0,
                &b.event.title,
            ))
    });
    // Each lane remembers the last column it uses.
    let mut lanes: Vec<usize> = Vec::new();
    for segment in &mut found {
        match lanes.iter().position(|&used| used < segment.first) {
            Some(lane) => {
                lanes[lane] = segment.last;
                segment.lane = lane;
            }
            None => {
                segment.lane = lanes.len();
                lanes.push(segment.last);
            }
        }
    }
    (found, lanes.len())
}

/// The minutes of `day` the occurrence covers (from midnight), or `None`
/// if it doesn't touch the day. Ends are clipped to the day.
pub fn minutes_on(o: &Occurrence, day: NaiveDate, tz: &Tz) -> Option<(i64, i64)> {
    let (start, end) = local_span(o, tz);
    let midnight = day.and_hms_opt(0, 0, 0)?;
    let next = midnight + Duration::days(1);
    let touches = start < next && (end > midnight || (start == end && start >= midnight));
    if !touches {
        return None;
    }
    let from = (start.max(midnight) - midnight).num_minutes();
    let to = (end.min(next) - midnight).num_minutes();
    Some((from, to.max(from)))
}

/// Side-by-side lanes for overlapping intervals `(start, end)`: for each,
/// its lane and how many lanes its group of overlapping intervals uses.
/// An interval ending when another starts doesn't overlap it.
pub fn lanes(intervals: &[(i64, i64)]) -> Vec<(usize, usize)> {
    let mut order: Vec<usize> = (0..intervals.len()).collect();
    order.sort_by_key(|&i| (intervals[i].0, -intervals[i].1));
    let mut result = vec![(0, 1); intervals.len()];
    let mut group: Vec<usize> = Vec::new();
    let mut group_end = i64::MIN;
    let mut lane_ends: Vec<i64> = Vec::new();
    fn close(group: &mut Vec<usize>, lane_ends: &mut Vec<i64>, result: &mut [(usize, usize)]) {
        for &i in group.iter() {
            result[i].1 = lane_ends.len().max(1);
        }
        group.clear();
        lane_ends.clear();
    }
    for i in order {
        let (start, end) = intervals[i];
        if !group.is_empty() && start >= group_end {
            close(&mut group, &mut lane_ends, &mut result);
            group_end = i64::MIN;
        }
        let lane = match lane_ends.iter().position(|&e| e <= start) {
            Some(lane) => {
                lane_ends[lane] = end;
                lane
            }
            None => {
                lane_ends.push(end);
                lane_ends.len() - 1
            }
        };
        result[i].0 = lane;
        group.push(i);
        group_end = group_end.max(end);
    }
    close(&mut group, &mut lane_ends, &mut result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use calendar_core::SyncStatus;

    fn tz() -> Tz {
        "America/Toronto".parse().unwrap()
    }

    fn date(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn occurrence(title: &str, timing: EventTiming) -> Occurrence {
        Occurrence {
            id: title.into(),
            event_id: title.into(),
            series_id: None,
            recurrence_id: None,
            calendar_id: "c".into(),
            title: title.into(),
            description: String::new(),
            location: String::new(),
            timing,
            rrule: None,
            reminders: Vec::new(),
            sync_status: SyncStatus::Saved,
            revision: 1,
        }
    }

    fn all_day(title: &str, first: &str, days: i64) -> Occurrence {
        occurrence(
            title,
            EventTiming::AllDay {
                start_date: date(first),
                end_date: date(first) + Duration::days(days),
            },
        )
    }

    fn timed(title: &str, start: &str, minutes: i64) -> Occurrence {
        let start = calendar_core::timing::resolve_local(
            &tz(),
            NaiveDateTime::parse_from_str(start, "%Y-%m-%d %H:%M").unwrap(),
        );
        occurrence(
            title,
            EventTiming::Zoned {
                start,
                end: start + Duration::minutes(minutes),
                time_zone: tz(),
            },
        )
    }

    #[test]
    fn text_is_cut_by_display_width() {
        let title = "Réunion très importante 会議 🎉";
        assert_eq!(width(title), 31, "the emoji takes two columns");
        assert_eq!(fit(title, 40), title);
        assert_eq!(fit(title, 31), title);
        assert_eq!(fit(title, 30), "Réunion très importante 会議 …");
        assert_eq!(fit(title, 10), "Réunion t…");
        // 会 is two columns: never half of it.
        assert_eq!(fit(title, 26), "Réunion très importante …");
        assert_eq!(fit(title, 27), "Réunion très importante 会…");
        assert!(fit(title, 27).chars().count() < title.chars().count());
        assert!(width(&fit(title, 26)) <= 26);
        assert_eq!(fit("abc", 1), "…");
        assert_eq!(fit("abc", 0), "");
    }

    #[test]
    fn months_have_the_week_rows_they_need() {
        // August 2026 starts on a Saturday: six rows with Monday first.
        let august = month_weeks(date("2026-08-14"), Weekday::Mon);
        assert_eq!(august.len(), 6);
        assert_eq!(august[0], date("2026-07-27"));
        // February 2026 starts on a Sunday: four rows with Sunday first.
        let february = month_weeks(date("2026-02-10"), Weekday::Sun);
        assert_eq!(
            february,
            [
                date("2026-02-01"),
                date("2026-02-08"),
                date("2026-02-15"),
                date("2026-02-22")
            ]
        );
        assert_eq!(month_weeks(date("2026-02-10"), Weekday::Mon).len(), 5);
        assert_eq!(
            week_start_of(date("2026-12-15"), Weekday::Mon),
            date("2026-12-14")
        );
        assert_eq!(
            week_start_of(date("2026-12-15"), Weekday::Sun),
            date("2026-12-13")
        );
        assert_eq!(
            week_start_of(date("2026-12-13"), Weekday::Sun),
            date("2026-12-13")
        );
    }

    #[test]
    fn a_band_crossing_a_week_is_cut_in_two() {
        // Sun 13 to Sat 19 Dec; weeks start on Monday.
        let events = vec![
            all_day("New York trip", "2026-12-13", 7),
            all_day("Christmas", "2026-12-25", 1),
            timed("Flames", "2026-12-15 19:00", 180),
            // Three days and a bit, timed: a band too.
            timed("Conference", "2026-12-14 09:00", 3 * 24 * 60 + 60),
        ];
        let (first_week, lanes) = segments(&events, date("2026-12-07"), 7, &tz());
        assert_eq!(lanes, 1);
        assert_eq!(first_week.len(), 1);
        let s = &first_week[0];
        assert_eq!((s.first, s.last, s.before, s.after), (6, 6, false, true));
        let (second_week, lanes) = segments(&events, date("2026-12-14"), 7, &tz());
        assert_eq!(lanes, 2);
        let trip = second_week
            .iter()
            .find(|s| s.event.title == "New York trip")
            .unwrap();
        assert_eq!(
            (trip.first, trip.last, trip.before, trip.after),
            (0, 5, true, false)
        );
        let conference = second_week
            .iter()
            .find(|s| s.event.title == "Conference")
            .unwrap();
        assert_eq!((conference.first, conference.last), (0, 3));
        assert_ne!(trip.lane, conference.lane);
        // Christmas fits on the first lane, after the shorter band.
        let (last_week, lanes) = segments(&events, date("2026-12-21"), 7, &tz());
        assert_eq!((last_week.len(), lanes), (1, 1));
        assert_eq!(
            day_position(&events[0], date("2026-12-14"), &tz()),
            Some((2, 7))
        );
        assert_eq!(day_position(&events[1], date("2026-12-25"), &tz()), None);
        assert_eq!(day_position(&events[2], date("2026-12-15"), &tz()), None);
    }

    #[test]
    fn overlapping_events_get_lanes() {
        // 19:00–22:00 with 19:00–20:00 and 19:30–21:00: three lanes; then
        // 22:00–23:00 starts a new group, alone.
        let result = lanes(&[(1140, 1320), (1140, 1200), (1170, 1260), (1320, 1380)]);
        assert_eq!(result, [(0, 3), (1, 3), (2, 3), (0, 1)]);
        // 9–10 and 10–11 touch but don't overlap.
        assert_eq!(lanes(&[(540, 600), (600, 660)]), [(0, 1), (0, 1)]);
        // A lane is reused once free: 9–12 | 9–10, then 10:30–11 below 9–10.
        assert_eq!(
            lanes(&[(540, 720), (540, 600), (630, 660)]),
            [(0, 2), (1, 2), (1, 2)]
        );
        assert!(lanes(&[]).is_empty());
    }

    #[test]
    fn minutes_are_clipped_to_the_day() {
        let late = timed("Late", "2026-12-15 22:00", 180);
        assert_eq!(
            minutes_on(&late, date("2026-12-15"), &tz()),
            Some((1320, 1440))
        );
        assert_eq!(minutes_on(&late, date("2026-12-16"), &tz()), Some((0, 60)));
        assert_eq!(minutes_on(&late, date("2026-12-17"), &tz()), None);
        assert!(!is_band(&late, &tz()));
    }
}

//! The day and week views: events over a day or more in a row above, the
//! rest at their times on an hour-by-hour timeline, side by side where
//! they overlap. On wide terminals a pane beside shows the selected event.
//!
//! Scrolling follows the selection: the selected event's start is kept a
//! third of the way down, so a resize never loses it. Without a selection
//! the timeline starts at the first event or 08:00, whichever is earlier.

use calendar_core::Occurrence;
use chrono::{NaiveDate, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;

use super::{color_of, details, frame_block, put, repeat, title};
use crate::theme::{EventFill, HourLines};
use crate::tui::layout;
use crate::tui::state::{DayHours, State};

/// The column of hours (and "All day").
const GUTTER: u16 = 9;
const PANE: u16 = 38;

pub fn draw(frame: &mut Frame, state: &State, area: Rect, days: &[NaiveDate]) {
    let theme = &state.theme;
    let tz = &state.tz;
    let n = days.len() as u16;
    let min_timeline = if n == 1 { 50 } else { GUTTER + 7 * 12 };
    let (main, pane) = if state.show_pane && area.width >= min_timeline + PANE {
        let [m, p] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(PANE)]).areas(area);
        (m, Some(p))
    } else {
        (area, None)
    };
    if let Some(pane) = pane {
        details::pane(frame, state, pane, state.selected_event());
    }
    let block = frame_block(theme);
    let inner = block.inner(main);
    frame.render_widget(block, main);
    if inner.width < GUTTER + n * 3 || inner.height < 3 {
        return;
    }
    let columns = Layout::horizontal(vec![Constraint::Ratio(1, u32::from(n)); usize::from(n)])
        .split(Rect {
            x: inner.x + GUTTER,
            width: inner.width - GUTTER,
            ..inner
        });
    // In the week, a line between days takes each column's first cell.
    let col_x = |i: usize| columns[i].x + u16::from(i > 0);
    let col_w = |i: usize| columns[i].right().saturating_sub(col_x(i));
    let selected = state.selected_event().map(|o| o.id.clone());
    let is_selected = |o: &Occurrence| selected.as_deref() == Some(o.id.as_str());
    let buf = frame.buffer_mut();
    let mut y = inner.y;

    if n > 1 {
        for (i, day) in days.iter().enumerate() {
            let mut style = theme.bold();
            if *day == state.day {
                style = theme.selected();
                repeat(buf, col_x(i), y, col_w(i), " ", style);
            }
            if *day == state.today {
                style = if *day == state.day {
                    style.add_modifier(Modifier::UNDERLINED)
                } else {
                    theme.today()
                };
            }
            put(
                buf,
                col_x(i) + 1,
                y,
                col_w(i).saturating_sub(1),
                &day.format("%a %-d").to_string(),
                style,
            );
        }
        y += 1;
    }

    // Events over a day or more: bands across the days they cover.
    let (segments, lanes) = layout::segments(&state.events, days[0], days.len(), tz);
    let room = usize::from(inner.bottom().saturating_sub(y).saturating_sub(4));
    let shown = lanes.min(room).min((usize::from(inner.height) / 4).max(1));
    for segment in segments.iter().filter(|s| s.lane < shown) {
        let row = y + segment.lane as u16;
        let x = col_x(segment.first);
        let right = columns[segment.last].right().saturating_sub(1);
        let width = right.saturating_sub(x);
        let chosen = is_selected(segment.event);
        let band = theme.band(color_of(state, segment.event));
        let filled = theme.event_fill == EventFill::Calendar || chosen;
        let style = if chosen { theme.selected() } else { band };
        // Filled, or a line in the calendar's colour as far as it goes.
        repeat(buf, x, row, width, if filled { " " } else { "─" }, style);
        let mut text = if segment.before {
            "◂".to_owned()
        } else {
            " ".to_owned()
        };
        text += title(segment.event);
        if let Some((day, total)) = (n == 1)
            .then(|| layout::day_position(segment.event, days[0], tz))
            .flatten()
        {
            text += &format!(" (day {day}/{total})");
        }
        let mut text_x = x;
        if !filled {
            text_x += put(buf, x, row, width, bar(theme), band);
        }
        let room = (x + width).saturating_sub(text_x + u16::from(segment.after));
        put(
            buf,
            text_x,
            row,
            room,
            &text,
            if filled { style } else { theme.text() },
        );
        if segment.after {
            put(
                buf,
                x + width - 1,
                row,
                1,
                "▸",
                if filled { style } else { band },
            );
        }
    }
    if shown > 0 {
        put(buf, inner.x + 1, y, GUTTER - 1, "All day", theme.muted());
        if lanes > shown {
            let hidden = segments.iter().filter(|s| s.lane >= shown).count();
            put(
                buf,
                inner.x + 1,
                y + shown as u16 - 1,
                GUTTER - 1,
                &format!("+{hidden} more"),
                theme.muted(),
            );
        }
        y += shown as u16;
        repeat(buf, inner.x, y, inner.width, "─", theme.grid());
        y += 1;
    }

    // The timeline.
    let body = Rect {
        y,
        height: inner.bottom().saturating_sub(y),
        ..inner
    };
    if body.height == 0 {
        return;
    }
    let timed: Vec<Vec<(&Occurrence, i64, i64)>> = days
        .iter()
        .map(|day| {
            state
                .on_day(*day)
                .into_iter()
                .filter(|(o, _)| !layout::is_band(o, tz))
                .filter_map(|(o, _)| {
                    let (a, b) = layout::minutes_on(o, *day, tz)?;
                    Some((o, a, b))
                })
                .collect()
        })
        .collect();
    let (h0, h1) = state.day_hours.hours();
    let (mut first, mut last) = (i64::from(h0) * 60, i64::from(h1) * 60);
    for &(_, a, b) in timed.iter().flatten() {
        first = first.min(a / 60 * 60);
        last = last.max(((b.max(a + 1) + 59) / 60) * 60);
    }
    let avail = i64::from(body.height);
    let (per_hour, first, last) = hour_rows(avail, first, last);
    let hours = (last - first) / 60;
    let total = per_hour * hours;
    let row_of = |m: i64| (m - first) * per_hour / 60;
    let end_row = |m: i64| ((m - first) * per_hour + 59) / 60;
    // The fewest minutes a row shows: shorter events still take a row.
    let per_row = 60 / per_hour;
    let selected_row = days
        .iter()
        .position(|d| *d == state.day)
        .and_then(|i| timed[i].iter().find(|(o, _, _)| is_selected(o)))
        .map(|&(_, a, _)| row_of(a));
    let top = if total <= avail {
        0
    } else {
        let anchor = match selected_row {
            Some(row) => row - avail / 3,
            // The first event or the working day's start, whichever is
            // earlier: no empty night above the day.
            None => {
                let start = i64::from(h0.max(DayHours::Work.hours().0)) * 60;
                let earliest = timed.iter().flatten().map(|e| e.1).min();
                row_of(earliest.map_or(start, |e| e.min(start)))
            }
        };
        anchor.clamp(0, total - avail)
    };

    let line = match theme.hour_lines {
        HourLines::Dotted => Some("┈"),
        HourLines::Solid => Some("─"),
        HourLines::None => None,
    };
    for hour in first / 60..last / 60 {
        let r = row_of(hour * 60) - top;
        if !(0..avail).contains(&r) {
            continue;
        }
        let row = body.y + r as u16;
        put(
            buf,
            inner.x + 1,
            row,
            5,
            &format!("{hour:02}:00"),
            theme.muted(),
        );
        if let Some(line) = line {
            for i in 0..days.len() {
                repeat(buf, col_x(i), row, col_w(i), line, theme.grid());
            }
        }
    }
    for r in 0..avail.min(total - top) {
        let row = body.y + r as u16;
        if n > 1 {
            for column in columns.iter().skip(1) {
                repeat(buf, column.x, row, 1, "│", theme.grid());
            }
        }
    }

    // Now, on today's column.
    let now = Utc::now().with_timezone(tz).naive_local();
    if let Some(i) = days.iter().position(|d| *d == now.date()) {
        let minute = (now - now.date().and_hms_opt(0, 0, 0).unwrap_or(now)).num_minutes();
        let r = row_of(minute) - top;
        if (first..last).contains(&minute) && (0..avail).contains(&r) {
            let row = body.y + r as u16;
            repeat(buf, col_x(i), row, col_w(i), "─", theme.today());
            put(buf, inner.x + 6, row, 2, "▸", theme.today());
        }
    }

    for (i, events) in timed.iter().enumerate() {
        let intervals: Vec<(i64, i64)> = events
            .iter()
            .map(|&(_, a, b)| (a, b.max(a + per_row)))
            .collect();
        let lanes = layout::lanes(&intervals);
        for (&(o, a, b), &(lane, count)) in events.iter().zip(&lanes) {
            let start = row_of(a);
            let end = end_row(b).max(start + 1);
            let (from, to) = (start.max(top), end.min(top + avail));
            if from >= to {
                continue;
            }
            let width = col_w(i);
            let lane_w = width / count as u16;
            let x = col_x(i) + lane as u16 * lane_w;
            let w = if lane + 1 == count {
                width - lane as u16 * lane_w
            } else {
                lane_w.saturating_sub(1)
            };
            if w == 0 {
                continue;
            }
            let chosen = days[i] == state.day && is_selected(o);
            let band = theme.band(color_of(state, o));
            let filled = theme.event_fill == EventFill::Calendar || chosen;
            let style = if chosen { theme.selected() } else { band };
            for r in from..to {
                let row = body.y + (r - top) as u16;
                // The event's own space: no hour line through it.
                repeat(
                    buf,
                    x,
                    row,
                    w,
                    " ",
                    if filled { style } else { theme.base() },
                );
                if !filled {
                    put(buf, x, row, 1, bar(theme), band);
                }
            }
            let text_x = x + u16::from(!filled);
            let room = w.saturating_sub(u16::from(!filled));
            let row = body.y + (from - top) as u16;
            let mut text = if start < top {
                "↑ ".to_owned()
            } else {
                String::new()
            };
            if n == 1 || room >= 14 {
                text += &format!("{:02}:{:02} ", a / 60, a % 60);
            }
            text += title(o);
            put(
                buf,
                text_x,
                row,
                room,
                &text,
                if filled { style } else { theme.text() },
            );
            if to - from > 1 && !o.location.trim().is_empty() {
                let style = if filled {
                    style.add_modifier(Modifier::DIM)
                } else {
                    theme.muted()
                };
                put(buf, text_x, row + 1, room, o.location.trim(), style);
            }
        }
    }
}

/// Rows per hour, and the minutes shown, for `avail` rows and the hours
/// `first..last` (minutes from midnight, on the hour). Every hour gets the
/// same rows. Rows left over show more hours (later ones first, then
/// earlier); when the whole day already shows, each hour gets a row more
/// and the timeline scrolls. With more hours than rows: one row an hour,
/// scrolling.
fn hour_rows(avail: i64, mut first: i64, mut last: i64) -> (i64, i64, i64) {
    let hours = (last - first) / 60;
    let mut per_hour = (avail / hours.max(1)).max(1);
    let mut spare = avail - per_hour * hours;
    while spare >= per_hour && (first > 0 || last < 24 * 60) {
        if last < 24 * 60 {
            last += 60;
        } else {
            first -= 60;
        }
        spare -= per_hour;
    }
    if spare > 0 && first == 0 && last == 24 * 60 {
        per_hour += 1;
    }
    (per_hour, first, last)
}

/// The bar beside an event drawn with a marker only.
fn bar(theme: &crate::theme::Theme) -> &str {
    if theme.event_marker.is_empty() {
        "▏"
    } else {
        &theme.event_marker
    }
}

#[cfg(test)]
mod tests {
    use super::hour_rows;

    #[test]
    fn hours_get_equal_rows_and_fill_the_height() {
        // Working hours, 08–18, in 33 rows: three rows each, and one
        // more hour after.
        assert_eq!(hour_rows(33, 8 * 60, 18 * 60), (3, 8 * 60, 19 * 60));
        // 08–22 in 33 rows: two rows each, widened to 08–24.
        assert_eq!(hour_rows(33, 8 * 60, 22 * 60), (2, 8 * 60, 24 * 60));
        // Then earlier hours, once the evening is shown.
        assert_eq!(hour_rows(40, 8 * 60, 24 * 60), (2, 4 * 60, 24 * 60));
        // The whole day in 33 rows: two rows an hour, scrolling.
        assert_eq!(hour_rows(33, 0, 24 * 60), (2, 0, 24 * 60));
        // Exactly one or two rows an hour: no scrolling.
        assert_eq!(hour_rows(24, 0, 24 * 60), (1, 0, 24 * 60));
        assert_eq!(hour_rows(48, 0, 24 * 60), (2, 0, 24 * 60));
        // Fewer rows than hours: one an hour, scrolling.
        assert_eq!(hour_rows(14, 0, 24 * 60), (1, 0, 24 * 60));
    }
}

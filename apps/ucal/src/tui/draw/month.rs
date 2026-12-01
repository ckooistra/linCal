//! The month: one row per week it needs, quiet rules (or boxes) between
//! them, events over several days as bands across the days they cover,
//! and the rest listed under each date.

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};

use super::{blank, color_of, frame_block, put, repeat, short, title};
use crate::theme::{EventFill, MonthGrid, Theme};
use crate::tui::layout;
use crate::tui::state::State;

/// A cell's background: the theme's, or its weekend or alternate-week
/// shade.
fn cell_style(theme: &Theme, week: usize, day: NaiveDate) -> Style {
    let mut style = theme.base();
    if let Some(bg) = theme.alternate_week_background()
        && week % 2 == 1
    {
        style = style.bg(bg);
    }
    if let Some(bg) = theme.weekend_background()
        && matches!(day.weekday(), Weekday::Sat | Weekday::Sun)
    {
        style = style.bg(bg);
    }
    style
}

pub fn draw(frame: &mut Frame, state: &State, area: Rect) {
    let theme = &state.theme;
    let block = frame_block(theme);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height < 3 || inner.width < 14 {
        return;
    }
    let weeks = layout::month_weeks(state.day, state.week_start);
    let boxes = theme.month_grid == MonthGrid::Boxes;
    let columns = Layout::horizontal([Constraint::Ratio(1, 7); 7]).split(inner);
    // Where a cell's text starts, and how wide it is (boxes keep a column
    // for the line between days).
    let text_x = |i: usize| columns[i].x + u16::from(boxes && i > 0) + 1;
    let text_width = |i: usize| (columns[i].right()).saturating_sub(text_x(i) + 1);
    let buf = frame.buffer_mut();

    for (i, column) in columns.iter().enumerate() {
        let name = (weeks[0] + Duration::days(i as i64))
            .format("%a")
            .to_string();
        put(buf, text_x(i), inner.y, column.width, &name, theme.bold());
    }

    let body = Rect {
        y: inner.y + 1,
        height: inner.height - 1,
        ..inner
    };
    let count = weeks.len() as u16;
    let (base, extra) = (body.height / count, body.height % count);
    let mut y = body.y;
    for (w, &week) in weeks.iter().enumerate() {
        let height = base + u16::from((w as u16) < extra);
        let row = Rect { y, height, ..body };
        y += height;
        if height == 0 {
            continue;
        }
        for (i, column) in columns.iter().enumerate() {
            let day = week + Duration::days(i as i64);
            blank(
                buf,
                Rect {
                    x: column.x,
                    y: row.y,
                    width: column.width,
                    height: row.height,
                },
                cell_style(theme, w, day),
            );
        }
        // The rule above the week, and in boxes the lines between days.
        repeat(buf, row.x, row.y, row.width, "─", theme.grid());
        if boxes {
            for column in columns.iter().skip(1) {
                repeat(buf, column.x, row.y, 1, "┼", theme.grid());
                for line in row.y + 1..row.bottom() {
                    repeat(buf, column.x, line, 1, "│", theme.grid());
                }
            }
        }
        if height < 2 {
            continue;
        }
        week_row(buf, state, row, week, w, &text_x, &text_width, &columns);
    }
}

#[allow(clippy::too_many_arguments)]
fn week_row(
    buf: &mut ratatui::buffer::Buffer,
    state: &State,
    row: Rect,
    week: NaiveDate,
    w: usize,
    text_x: &dyn Fn(usize) -> u16,
    text_width: &dyn Fn(usize) -> u16,
    columns: &[Rect],
) {
    let theme = &state.theme;
    let tz = &state.tz;
    let dates_y = row.y + 1;
    for (i, column) in columns.iter().enumerate() {
        let day = week + Duration::days(i as i64);
        let other_month = day.month() != state.day.month();
        let text = if other_month && (day.day() == 1 || i == 0 && w == 0) {
            day.format("%b %-d").to_string()
        } else {
            day.day().to_string()
        };
        let mut style = if other_month {
            theme.muted()
        } else {
            theme.bold()
        };
        if day == state.day {
            style = theme.selected();
            let x = text_x(i) - 1;
            repeat(buf, x, dates_y, column.right() - x, " ", style);
        }
        if day == state.today {
            style = if day == state.day {
                style.add_modifier(Modifier::UNDERLINED)
            } else {
                theme.today()
            };
        }
        put(buf, text_x(i), dates_y, text_width(i), &text, style);
    }

    // Bands first: they line up across the week.
    let avail = usize::from(row.height.saturating_sub(2));
    if avail == 0 {
        return;
    }
    let content_y = row.y + 2;
    let (segments, lanes) = layout::segments(&state.events, week, 7, tz);
    let selected_id = state.selected_event().map(|o| o.id.clone());
    for segment in segments.iter().filter(|s| s.lane < avail) {
        let y = content_y + segment.lane as u16;
        let x = text_x(segment.first) - 1;
        // To the end of its last day, less a space before the next.
        let right = columns[segment.last].right().saturating_sub(1);
        let width = right.saturating_sub(x);
        let mut style = theme.band(color_of(state, segment.event));
        if selected_id.as_deref() == Some(segment.event.id.as_str()) {
            style = theme.selected();
        }
        let filled = theme.event_fill == EventFill::Calendar
            || selected_id.as_deref() == Some(segment.event.id.as_str());
        if filled {
            repeat(buf, x, y, width, " ", style);
        } else {
            repeat(buf, x, y, width, "─", style);
        }
        let mut text = String::new();
        if segment.before {
            text.push('◂');
        } else if !filled && !theme.event_marker.is_empty() {
            text.push_str(&theme.event_marker);
        } else {
            text.push(' ');
        }
        text.push_str(title(segment.event));
        text.push(' ');
        let text_style = if filled { style } else { theme.text() };
        let room = width.saturating_sub(u16::from(segment.after));
        let used = put(buf, x, y, room, &text, text_style);
        if !filled && used > 0 && !segment.before && !theme.event_marker.is_empty() {
            // The marker in the calendar's colour, the title in the text's.
            put(buf, x, y, 1, &theme.event_marker, style);
        }
        if segment.after {
            put(buf, x + width - 1, y, 1, "▸", style);
        }
    }

    // Then each day's other events, and "+N more" when they don't fit.
    for (i, _) in columns.iter().enumerate() {
        let day = week + Duration::days(i as i64);
        let timed: Vec<_> = state
            .on_day(day)
            .into_iter()
            .filter(|(o, _)| !layout::is_band(o, tz))
            .collect();
        let bands_here: Vec<_> = segments
            .iter()
            .filter(|s| s.first <= i && i <= s.last)
            .collect();
        let needed = lanes + timed.len();
        let (lane_rows, timed_rows, more) = if needed <= avail {
            (lanes, timed.len(), 0)
        } else {
            let rows = avail - 1;
            let lane_rows = lanes.min(rows);
            let timed_rows = (rows - lane_rows).min(timed.len());
            let hidden_bands = bands_here.iter().filter(|s| s.lane >= lane_rows).count();
            (
                lane_rows,
                timed_rows,
                hidden_bands + timed.len() - timed_rows,
            )
        };
        for (k, (o, label)) in timed.iter().take(timed_rows).enumerate() {
            let y = content_y + (lane_rows + k) as u16;
            let mut x = text_x(i);
            let mut room = text_width(i);
            if !theme.event_marker.is_empty() {
                let used = put(
                    buf,
                    x,
                    y,
                    room,
                    &theme.event_marker,
                    theme.marker(color_of(state, o)),
                );
                x += used;
                room = room.saturating_sub(used);
            }
            let time = short(label);
            if !time.is_empty() {
                let used = put(buf, x, y, room, &format!("{time} "), theme.muted());
                x += used;
                room = room.saturating_sub(used);
            }
            put(buf, x, y, room, title(o), theme.text());
        }
        if more > 0 {
            let y = content_y + avail as u16 - 1;
            let x = text_x(i) - 1;
            let style = cell_style(theme, w, day);
            repeat(buf, x, y, columns[i].right() - x, " ", style);
            put(
                buf,
                text_x(i),
                y,
                text_width(i),
                &format!("+{more} more"),
                theme.muted(),
            );
        }
    }
}

//! The agenda and search results: a rail of dates, a time column of fixed
//! width so the titles line up, and on wide terminals a preview of the
//! selected event.

use chrono::Datelike;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::{color_of, details, frame_block, put, repeat, title};
use crate::show;
use crate::tui::layout;
use crate::tui::state::{AGENDA_DAYS, State};

/// Widest list that still leaves room for the preview, and the preview's width.
const MIN_LIST: u16 = 56;
const PANE: u16 = 40;
const TIME: u16 = 9;

/// "All day", "09:30", "22:00 →" or "→ 06:00": a column of one width.
fn time_text(label: &str) -> String {
    match label {
        "all day" => "All day".to_owned(),
        l if l.contains('–') => l.split('–').next().unwrap_or(l).to_owned(),
        l => l.to_owned(),
    }
}

/// One line of the list.
enum Row<'a> {
    /// The rule between two days.
    Rule,
    Event {
        index: usize,
        /// The date, on the first event of each day.
        date: Option<chrono::NaiveDate>,
        o: &'a calendar_core::Occurrence,
        label: &'a str,
    },
}

pub fn draw(frame: &mut Frame, state: &State, area: Rect) {
    let theme = &state.theme;
    let list = state.list();
    let empty = match &state.search {
        Some(search) if search.results.is_none() && !search.editing => {
            Some("Searching…".to_owned())
        }
        Some(search) if search.results.is_none() => {
            Some("Type words to find, then Enter.".to_owned())
        }
        Some(search) if list.is_empty() => Some(format!("Nothing found for “{}”.", search.query)),
        None if list.is_empty() => Some(format!(
            "No events in these {AGENDA_DAYS} days. Page Down shows the next ones."
        )),
        _ => None,
    };
    if let Some(text) = empty {
        frame.render_widget(
            Paragraph::new(Line::styled(text, theme.muted())).block(frame_block(theme)),
            area,
        );
        return;
    }
    let selected = state.search.as_ref().map_or(state.selected, |s| s.selected);
    let (list_area, pane_area) = if state.show_pane && area.width >= MIN_LIST + PANE {
        let [l, p] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(PANE)]).areas(area);
        (l, Some(p))
    } else {
        (area, None)
    };

    let mut rows = Vec::new();
    let mut last_day = None;
    for (index, (day, o, label)) in list.iter().enumerate() {
        let first = last_day != Some(*day);
        if first && last_day.is_some() {
            rows.push(Row::Rule);
        }
        last_day = Some(*day);
        rows.push(Row::Event {
            index,
            date: first.then_some(*day),
            o,
            label,
        });
    }
    // The date of the selected row's day stays in view when scrolling.
    let cursor = rows
        .iter()
        .position(|r| matches!(r, Row::Event { index, .. } if *index == selected))
        .unwrap_or(0);

    let block = frame_block(theme);
    let inner = block.inner(list_area);
    frame.render_widget(block, list_area);
    let height = usize::from(inner.height);
    if height == 0 || inner.width < 12 {
        return;
    }
    let top = (cursor + 1).saturating_sub(height);
    let this_year = state.today.year();
    let rail = list
        .iter()
        .map(|(day, _, _)| rail_text(*day, this_year))
        .map(|t| layout::width(&t))
        .max()
        .unwrap_or(10) as u16
        + 2;
    let buf = frame.buffer_mut();
    for (line, row) in rows.iter().skip(top).take(height).enumerate() {
        let y = inner.y + line as u16;
        match row {
            Row::Rule => repeat(buf, inner.x, y, inner.width, "─", theme.grid()),
            Row::Event {
                index,
                date,
                o,
                label,
            } => {
                let focused = *index == selected;
                if focused {
                    repeat(
                        buf,
                        inner.x + rail,
                        y,
                        inner.width.saturating_sub(rail),
                        " ",
                        theme.selected(),
                    );
                }
                if let Some(day) = date {
                    let style = if *day == state.today {
                        theme.today()
                    } else {
                        theme.accent()
                    };
                    put(
                        buf,
                        inner.x + 1,
                        y,
                        rail - 1,
                        &rail_text(*day, this_year),
                        style,
                    );
                }
                let row_style = |base| if focused { theme.selected() } else { base };
                let mut x = inner.x + rail;
                let right = inner.right();
                let time = time_text(label);
                put(
                    buf,
                    x,
                    y,
                    TIME.min(right - x),
                    &time,
                    row_style(theme.muted()),
                );
                x += TIME.min(right - x);
                if !theme.event_marker.is_empty() && x < right {
                    let marker = theme.marker(color_of(state, o));
                    let marker = match marker.fg {
                        Some(fg) if focused => theme.selected().fg(fg),
                        _ => marker,
                    };
                    x += put(buf, x, y, right - x, &theme.event_marker, marker);
                    x += put(buf, x, y, right - x, " ", row_style(theme.text()));
                }
                let mut text = title(o).to_owned();
                let day = date.or(list.get(*index).map(|(d, _, _)| *d));
                if let Some((n, total)) = day.and_then(|d| layout::day_position(o, d, &state.tz)) {
                    text += &format!(" (day {n}/{total})");
                }
                // The title always; then what fits of the rest, in order.
                let used = put(
                    buf,
                    x,
                    y,
                    right.saturating_sub(x),
                    &text,
                    row_style(theme.text()),
                );
                x += used;
                let mut extras = Vec::new();
                if !o.location.trim().is_empty() {
                    extras.push(format!(" · {}", o.location.trim()));
                }
                if let Some(c) = state.calendar(&o.calendar_id) {
                    extras.push(format!("  ({})", c.name));
                }
                if let Some(note) = show::status_note(o.sync_status) {
                    extras.push(format!("  {note}"));
                }
                for extra in extras {
                    let w = layout::width(&extra) as u16;
                    if x + w > right {
                        break;
                    }
                    x += put(buf, x, y, w, &extra, row_style(theme.muted()));
                }
            }
        }
    }
    if let Some(pane) = pane_area {
        details::pane(frame, state, pane, state.selected_event());
    }
}

/// "Tue 15 Dec", with the year when it isn't this year's.
fn rail_text(day: chrono::NaiveDate, this_year: i32) -> String {
    if day.year() == this_year {
        day.format("%a %-d %b").to_string()
    } else {
        day.format("%a %-d %b %Y").to_string()
    }
}

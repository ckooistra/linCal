//! Drawing the state with ratatui. Reads [`State`], changes nothing.
//!
//! Every colour comes from the theme ([`crate::theme::Theme`]): this code
//! asks for roles (muted, selected, today, a calendar's band, …), never for
//! a colour. Where things go is worked out in [`super::layout`].
//!
//! - `month.rs`: the month grid, with bands for events over several days;
//! - `agenda.rs`: the agenda and search results, with a rail of dates;
//! - `timeline.rs`: the day and week views, hour by hour;
//! - `details.rs`: an event's details, in a popup or a pane.

mod agenda;
mod details;
mod month;
#[cfg(test)]
mod tests;
mod timeline;

use calendar_core::Occurrence;
use chrono::{Datelike, Duration};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Layout, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};

use super::layout;
use super::state::{
    Action, CALENDAR, Choice, DATE, FIELDS, Form, LENGTH, Overlay, PickerRow, State, TIME, View,
};
use crate::theme::{Source, Theme};
use crate::visibility::Selection;

pub fn draw(frame: &mut Frame, state: &State) {
    let area = frame.area();
    frame.render_widget(Block::new().style(state.theme.base()), area);
    let [top, main, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(area);
    top_bar(frame, state, top);
    if state.search.is_some() || state.view == View::Agenda {
        agenda::draw(frame, state, main);
    } else {
        match state.view {
            View::Month => month::draw(frame, state, main),
            View::Week => {
                let (start, _) = state.range();
                let days: Vec<_> = (0..7).map(|i| start + Duration::days(i)).collect();
                timeline::draw(frame, state, main, &days);
            }
            _ => timeline::draw(frame, state, main, &[state.day]),
        }
    }
    status_bar(frame, state, bottom);
    match &state.overlay {
        Overlay::None => {}
        Overlay::Details(event) => details::popup(frame, state, event),
        Overlay::Palette { query, selected } => palette(frame, state, query, *selected),
        Overlay::Form(form) => form_popup(frame, state, form),
        Overlay::Choose(choice) => choose(frame, &state.theme, choice),
        Overlay::Calendars(selected) => picker(frame, state, *selected),
        Overlay::Themes { selected, .. } => themes(frame, state, *selected),
    }
}

/// Writes `text` at (`x`, `y`), cut with `…` to `max` columns and to the
/// buffer's edge. Returns the columns used.
fn put(buf: &mut Buffer, x: u16, y: u16, max: u16, text: &str, style: Style) -> u16 {
    let area = buf.area;
    if !area.contains(Position::new(x, y)) {
        return 0;
    }
    let max = max.min(area.right() - x);
    if max == 0 {
        return 0;
    }
    let text = layout::fit(text, usize::from(max));
    let (end, _) = buf.set_stringn(x, y, &text, usize::from(max), style);
    end - x
}

/// Writes `symbol` over `width` columns from (`x`, `y`).
fn repeat(buf: &mut Buffer, x: u16, y: u16, width: u16, symbol: &str, style: Style) {
    let area = buf.area;
    for x in x..x.saturating_add(width).min(area.right()) {
        if area.contains(Position::new(x, y)) {
            buf[(x, y)].set_symbol(symbol).set_style(style);
        }
    }
}

/// Clears `rect` to spaces in `style`.
fn blank(buf: &mut Buffer, rect: Rect, style: Style) {
    let rect = rect.intersection(buf.area);
    for y in rect.top()..rect.bottom() {
        repeat(buf, rect.x, y, rect.width, " ", style);
    }
}

/// The frame around a view or pane, in the theme's border style.
fn frame_block(theme: &Theme) -> Block<'static> {
    match theme.borders {
        Some(kind) => Block::bordered()
            .border_type(kind)
            .border_style(theme.border()),
        None => Block::new(),
    }
}

/// A dot in the calendar's colour.
fn dot(state: &State, calendar_id: &str) -> Span<'static> {
    let color = state.calendar(calendar_id).map(|c| c.color.as_str());
    Span::styled("●", state.theme.marker(color))
}

/// The calendar's colour (`#rrggbb`) of an event, for the theme to use.
fn color_of<'a>(state: &'a State, o: &Occurrence) -> Option<&'a str> {
    state.calendar(&o.calendar_id).map(|c| c.color.as_str())
}

fn title(o: &Occurrence) -> &str {
    if o.title.trim().is_empty() {
        "(No title)"
    } else {
        o.title.trim()
    }
}

/// The start of a label, for narrow places: `09:30`, `→` or nothing (all day).
fn short(label: &str) -> &str {
    if label == "all day" {
        ""
    } else {
        label.split(['–', ' ']).next().unwrap_or(label)
    }
}

fn heading(state: &State) -> String {
    if let Some(search) = &state.search {
        return match &search.results {
            Some(found) if !search.editing => {
                format!("“{}” · {} found", search.query, found.len())
            }
            _ => String::new(),
        };
    }
    let (start, end) = state.range();
    let last = end - Duration::days(1);
    match state.view {
        View::Month => state.day.format("%B %Y").to_string(),
        View::Week => {
            let first = if start.month() == last.month() {
                start.format("%-d")
            } else {
                start.format("%-d %b")
            };
            format!(
                "{first} – {} · week {}",
                last.format("%-d %b %Y"),
                state.day.iso_week().week()
            )
        }
        View::Day => state.day.format("%A %-d %B %Y").to_string(),
        View::Agenda => format!(
            "{} – {}",
            start.format("%a %-d %b"),
            last.format("%a %-d %b %Y")
        ),
    }
}

/// `left` at the start of a one-line `area` and, if there is room for
/// both, `right` at its end.
fn sides(frame: &mut Frame, area: Rect, left: Line, right: Line) {
    let fits = left.width() + right.width() < usize::from(area.width);
    frame.render_widget(Paragraph::new(left), area);
    if fits {
        frame.render_widget(Paragraph::new(right).alignment(Alignment::Right), area);
    }
}

fn top_bar(frame: &mut Frame, state: &State, area: Rect) {
    let theme = &state.theme;
    let name = match (&state.search, state.view) {
        (Some(_), _) => "SEARCH",
        (None, View::Month) => "MONTH",
        (None, View::Week) => "WEEK",
        (None, View::Day) => "DAY",
        (None, View::Agenda) => "AGENDA",
    };
    let left = Line::from(vec![
        Span::styled(theme.label_text(name), theme.label()),
        Span::raw("  "),
        Span::styled(heading(state), theme.bold()),
    ]);
    let tabs: Vec<Span> = [
        (View::Month, "Month"),
        (View::Week, "Week"),
        (View::Day, "Day"),
        (View::Agenda, "Agenda"),
    ]
    .into_iter()
    .flat_map(|(view, name)| {
        let style = if view == state.view && state.search.is_none() {
            theme.accent()
        } else {
            theme.muted()
        };
        [
            Span::styled(format!("[{}]{}", &name[..1], &name[1..]), style),
            Span::raw(" "),
        ]
    })
    .collect();
    sides(frame, area, left, Line::from(tabs));
}

/// The keys worth showing now, most useful first.
fn hints(state: &State) -> Vec<&'static str> {
    let mut keys: Vec<&str> = if state.search.is_some() || state.view == View::Agenda {
        vec![
            "↑↓ event",
            "Enter details",
            "i preview",
            "e edit",
            "x delete",
            "n new",
        ]
    } else {
        match state.view {
            View::Month => vec![
                "←→ day",
                "↑↓ week",
                "PgUp/PgDn month",
                "Enter open day",
                "n new",
            ],
            _ => vec![
                "↑↓ event",
                "←→ day",
                "Enter details",
                "i pane",
                "H hours",
                "e edit",
                "x delete",
                "n new",
            ],
        }
    };
    keys.extend(["/ search", "c calendars", "T theme", "q quit"]);
    keys
}

fn status_bar(frame: &mut Frame, state: &State, area: Rect) {
    let theme = &state.theme;
    if let Some(search) = state.search.as_ref().filter(|s| s.editing) {
        let text = Line::from(format!(" Search: {}", search.query));
        let width = text.width() as u16;
        sides(
            frame,
            area,
            text,
            Line::styled("Enter search · Esc cancel ", theme.muted()),
        );
        frame.set_cursor_position(Position::new(area.x + width.min(area.width), area.y));
        return;
    }
    let left = if let Some(message) = &state.message {
        Line::from(format!(" {message}"))
    } else if !state.syncing.is_empty() {
        Line::from(" ⟳ Syncing…")
    } else if state.attention > 0 {
        let who = if state.attention == 1 {
            "An account needs"
        } else {
            "Some accounts need"
        };
        Line::styled(
            format!(" ⚠ {who} attention: run `ucal calendars`"),
            theme.warning(),
        )
    } else {
        match state.hidden_count() {
            0 => Line::from(""),
            1 => Line::styled(" 1 calendar hidden (c)", theme.muted()),
            n => Line::styled(format!(" {n} calendars hidden (c)"), theme.muted()),
        }
    };
    // As many hints as fit beside the message, always ending with help.
    let room = usize::from(area.width).saturating_sub(left.width() + 2);
    let mut shown = String::new();
    for hint in hints(state) {
        let next = format!("{shown}{hint}  ");
        if layout::width(&next) + layout::width("? commands ") > room {
            break;
        }
        shown = next;
    }
    shown += "? commands ";
    sides(frame, area, left, Line::styled(shown, theme.muted()));
}

/// A box of `width` × `height` in the middle of the screen (smaller if the
/// screen is).
fn popup(
    frame: &mut Frame,
    theme: &Theme,
    width: u16,
    height: u16,
    title: &str,
) -> (Rect, Block<'static>) {
    let area = frame.area();
    let (width, height) = (width.min(area.width), height.min(area.height));
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    (rect, popup_block(frame, theme, rect, title))
}

fn popup_block(frame: &mut Frame, theme: &Theme, rect: Rect, title: &str) -> Block<'static> {
    frame.render_widget(Clear, rect);
    Block::bordered()
        .border_type(theme.borders.unwrap_or_default())
        .title(Span::styled(format!(" {title} "), theme.accent()))
        .border_style(theme.accent())
        .style(theme.base())
}

fn form_popup(frame: &mut Frame, state: &State, form: &Form) {
    let theme = &state.theme;
    let name = if form.editing.is_some() {
        "Change event"
    } else {
        "New event"
    };
    let (rect, block) = popup(frame, theme, 64, 14, name);
    let hints = [
        "",
        "today, fri, 2026-12-24",
        "14:00, 2:30pm, 9-10:30am; empty: all day",
        "45m, 1h30m, 2d",
        "",
        "",
    ];
    let mut lines = Vec::new();
    let mut cursor = None;
    for (i, name) in FIELDS.iter().enumerate() {
        let focused = i == form.focus;
        let value = if i == CALENDAR {
            let writable = state.writable();
            let name = writable.get(form.calendar).map_or("", |c| c.name.as_str());
            let mut spans = vec![Span::raw("‹ ")];
            if let Some(c) = writable.get(form.calendar) {
                spans.push(dot(state, &c.id));
                spans.push(Span::raw(" "));
            }
            spans.push(Span::raw(format!("{name} ›")));
            spans
        } else {
            let text = &form.values[i];
            if focused {
                cursor = Some((
                    rect.x + 1 + 11 + layout::width(text) as u16,
                    rect.y + 1 + i as u16,
                ));
            }
            let mut spans = vec![Span::raw(text.clone())];
            if text.is_empty() && !hints[i].is_empty() {
                spans.push(Span::styled(hints[i], theme.muted()));
            }
            spans
        };
        let mut spans = vec![Span::styled(
            format!("{name:<10} "),
            if focused {
                theme.accent()
            } else {
                theme.muted()
            },
        )];
        spans.extend(value);
        lines.push(Line::from(spans));
    }
    lines.push(Line::from(""));
    // What will be saved, read back as it's typed.
    match state.form_timing(form) {
        Ok(timing) => {
            let calendar = state.writable().get(form.calendar).map(|c| c.name.clone());
            let mut text = details::when_timing(&timing, &state.tz);
            if let Some(calendar) = calendar {
                text += &format!(" · {calendar}");
            }
            lines.push(Line::styled(text, theme.accent()));
        }
        Err(e) => lines.push(Line::styled(e, theme.error())),
    }
    if form.saving {
        lines.push(Line::from("Saving…"));
    } else if let Some(error) = &form.error {
        lines.push(Line::styled(error.clone(), theme.error()));
    }
    let hint = match form.focus {
        DATE => " ←→ day · ↑↓ week · PgUp/PgDn month · Enter choose ",
        TIME => " ↑↓ 15 min · PgUp/PgDn hour · Enter choose ",
        LENGTH => " ↑↓ longer or shorter · Enter choose ",
        CALENDAR => " ←→ calendar · Tab next · Enter save · Esc cancel ",
        _ => " Tab next · Enter save · Esc cancel ",
    };
    frame.render_widget(
        Paragraph::new(lines)
            .block(block.title_bottom(Line::styled(hint, theme.muted())))
            .wrap(Wrap { trim: false }),
        rect,
    );
    match form.focus {
        DATE => {
            let day = calendar_core::input::parse_date(&form.values[DATE], state.today).ok();
            mini_month(frame, state, rect, day);
        }
        TIME => time_list(frame, state, rect, form),
        LENGTH => length_list(frame, state, rect, form),
        _ => {}
    }
    if let Some((x, y)) = cursor
        && x < rect.right()
        && y < rect.bottom()
    {
        frame.set_cursor_position(Position::new(x, y));
    }
}

/// Where a picker goes: right of the form; else inside its right side
/// under the date, over only the example text of the fields not being
/// typed in.
fn beside(frame: &Frame, form: Rect, width: u16, height: u16) -> Rect {
    let area = frame.area();
    let (x, y) = if form.right() + width <= area.right() {
        (form.right(), form.y)
    } else {
        (form.right().saturating_sub(width + 1), form.y + 2)
    };
    Rect::new(x, y, width, height).intersection(area)
}

/// A short list beside the form, the chosen row highlighted (none when
/// nothing is chosen yet), with a note at the bottom.
fn pick_list(
    frame: &mut Frame,
    state: &State,
    form: Rect,
    title: &str,
    rows: &[String],
    chosen: Option<usize>,
    note: &str,
) {
    let theme = &state.theme;
    let width = 16;
    let rect = beside(frame, form, width, rows.len() as u16 + 2);
    let block = popup_block(frame, theme, rect, title)
        .title_bottom(Line::styled(note.to_owned(), theme.muted()));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let buf = frame.buffer_mut();
    for (i, row) in rows.iter().enumerate() {
        let y = inner.y + i as u16;
        let style = if Some(i) == chosen {
            repeat(buf, inner.x, y, inner.width, " ", theme.selected());
            theme.selected()
        } else {
            theme.text()
        };
        put(
            buf,
            inner.x + 2,
            y,
            inner.width.saturating_sub(2),
            row,
            style,
        );
    }
}

/// The times around the one typed, a quarter hour apart: ↑↓ moves
/// through them.
fn time_list(frame: &mut Frame, state: &State, form_rect: Rect, form: &Form) {
    let typed = calendar_core::input::parse_time_span(&form.values[TIME]).ok();
    let base = typed.map_or(9 * 60, |(start, _)| {
        i64::from(chrono::Timelike::num_seconds_from_midnight(&start) / 60)
    });
    let rows: Vec<String> = (-3..=3)
        .map(|k| {
            let m = (base + 15 * k).rem_euclid(24 * 60);
            format!("{:02}:{:02}", m / 60, m % 60)
        })
        .collect();
    let (chosen, note) = match typed {
        Some(_) => (Some(3), " PgUp/Dn: hour "),
        None => (None, " all day · ↑ 09:00 "),
    };
    pick_list(frame, state, form_rect, "Time", &rows, chosen, note);
}

/// The usual lengths around the current one: ↑↓ moves through them.
fn length_list(frame: &mut Frame, state: &State, form_rect: Rect, form: &Form) {
    let all_day = form.values[TIME].trim().is_empty();
    let steps = super::state::length_steps(all_day);
    let current = super::state::form_length(form);
    let at = steps.iter().position(|&s| s == current);
    // Seven rows, the current one in the middle where possible.
    let centre = at.unwrap_or_else(|| steps.iter().position(|&s| s > current).unwrap_or(0));
    let first = centre.saturating_sub(3).min(steps.len().saturating_sub(7));
    let rows: Vec<String> = steps
        .iter()
        .skip(first)
        .take(7)
        .map(|&m| calendar_core::input::format_length(Duration::minutes(m)))
        .collect();
    let note = if all_day {
        " whole days "
    } else {
        " ↑↓ longer "
    };
    pick_list(
        frame,
        state,
        form_rect,
        "Length",
        &rows,
        at.map(|i| i - first),
        note,
    );
}

/// A small month beside the form while its date is focused: the date
/// typed is selected, today underlined.
fn mini_month(frame: &mut Frame, state: &State, form: Rect, day: Option<chrono::NaiveDate>) {
    let theme = &state.theme;
    let shown = day.unwrap_or(state.today);
    let weeks = layout::month_weeks(shown, state.week_start);
    let (width, height) = (23, weeks.len() as u16 + 3);
    let rect = beside(frame, form, width, height);
    let block = popup_block(frame, theme, rect, &shown.format("%B %Y").to_string());
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let buf = frame.buffer_mut();
    for i in 0..7 {
        let name = (weeks[0] + Duration::days(i)).format("%a").to_string();
        put(
            buf,
            inner.x + 3 * i as u16,
            inner.y,
            2,
            &name[..2],
            theme.muted(),
        );
    }
    for (w, week) in weeks.iter().enumerate() {
        for i in 0..7 {
            let date = *week + Duration::days(i);
            let mut style = if date.month() == shown.month() {
                theme.text()
            } else {
                theme.muted()
            };
            if date == state.today {
                style = theme.today();
            }
            if Some(date) == day {
                style = theme.selected();
            }
            put(
                buf,
                inner.x + 3 * i as u16,
                inner.y + 1 + w as u16,
                2,
                &format!("{:>2}", date.day()),
                style,
            );
        }
    }
}

/// The command palette: what's typed, then the commands it finds, each
/// with its key.
fn palette(frame: &mut Frame, state: &State, query: &str, selected: usize) {
    let theme = &state.theme;
    let items = state.palette_items(query);
    let area = frame.area();
    let width = 72.min(area.width);
    let height = (items.len() as u16 + 4).clamp(6, area.height.saturating_sub(2).max(3));
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + 1.min(area.height),
        width,
        height.min(area.height),
    );
    let block = popup_block(frame, theme, rect, "Commands").title_bottom(Line::styled(
        " type to find · ↑↓ choose · Enter run · Esc close ",
        theme.muted(),
    ));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.height < 2 {
        return;
    }
    let buf = frame.buffer_mut();
    let prompt = format!("› {query}");
    put(
        buf,
        inner.x + 1,
        inner.y,
        inner.width.saturating_sub(1),
        &prompt,
        theme.bold(),
    );
    let cursor_x = inner.x + 1 + layout::width(&prompt) as u16;
    let list = Rect {
        y: inner.y + 2,
        height: inner.height.saturating_sub(2),
        ..inner
    };
    if items.is_empty() {
        put(
            buf,
            list.x + 1,
            list.y,
            list.width,
            "Nothing matches. Esc closes.",
            theme.muted(),
        );
    }
    let rows = usize::from(list.height);
    let top = (selected + 1).saturating_sub(rows);
    for (n, command) in items.iter().enumerate().skip(top).take(rows) {
        let y = list.y + (n - top) as u16;
        let row_style = if n == selected {
            repeat(buf, list.x, y, list.width, " ", theme.selected());
            theme.selected()
        } else {
            theme.text()
        };
        let right = format!("{}  {:>5} ", command.section, command.key);
        let right_width = layout::width(&right) as u16;
        let title_room = list.width.saturating_sub(right_width + 2);
        put(buf, list.x + 1, y, title_room, &command.title, row_style);
        let muted = if n == selected {
            theme.selected()
        } else {
            theme.muted()
        };
        put(
            buf,
            list.right().saturating_sub(right_width),
            y,
            right_width,
            &right,
            muted,
        );
    }
    if cursor_x < inner.right() {
        frame.set_cursor_position(Position::new(cursor_x, inner.y));
    }
}

/// Which occurrences of a repeating event to change or delete; or, for
/// one that doesn't repeat, whether to delete it.
fn choose(frame: &mut Frame, theme: &Theme, choice: &Choice) {
    let event = title(&choice.event);
    let deleting = matches!(choice.action, Action::Delete);
    let mut lines = vec![Line::styled(event.to_owned(), theme.bold()), Line::from("")];
    let options: &[(&str, &str)] = match (choice.event.series_id.is_some(), deleting) {
        (true, true) => &[
            ("o", "Delete only this occurrence"),
            ("f", "Delete this and the following ones"),
            ("a", "Delete all occurrences"),
            ("Esc", "Keep it"),
        ],
        (true, false) if choice.moves() => {
            &[("a", "Move all occurrences"), ("Esc", "Back to the form")]
        }
        (true, false) => &[
            ("o", "Change only this occurrence"),
            ("f", "Change this and the following ones"),
            ("a", "Change all occurrences"),
            ("Esc", "Back to the form"),
        ],
        (false, _) => &[("y", "Delete it"), ("Esc", "Keep it")],
    };
    lines.extend(options.iter().map(|(key, what)| {
        Line::from(vec![
            Span::styled(format!(" {key:<5}"), theme.bold()),
            Span::raw(*what),
        ])
    }));
    if choice.moves() && choice.event.series_id.is_some() {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            "It moves with all its occurrences.",
            theme.muted(),
        ));
    }
    let name = match (choice.event.series_id.is_some(), deleting) {
        (true, true) => "Delete a repeating event",
        (true, false) => "Change a repeating event",
        (false, _) => "Delete event",
    };
    let (rect, block) = popup(frame, theme, 52, lines.len() as u16 + 2, name);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        rect,
    );
}

/// `lines` in `rect`, scrolled so that line `cursor` is visible.
fn scrolled_list(frame: &mut Frame, rect: Rect, block: Block, lines: Vec<Line>, cursor: usize) {
    let inner = rect.height.saturating_sub(2) as usize;
    let scroll = (cursor + 1).saturating_sub(inner) as u16;
    frame.render_widget(Paragraph::new(lines).scroll((scroll, 0)).block(block), rect);
}

/// The calendars shown: every one, a group's, or each on its own.
fn picker(frame: &mut Frame, state: &State, selected: usize) {
    let theme = &state.theme;
    let selection = state.selection();
    let check = |on: bool| if on { "[x] " } else { "[ ] " };
    let mut lines = Vec::new();
    let mut cursor_line = 0;
    let mut account = None;
    for (i, row) in state.picker_rows().into_iter().enumerate() {
        let mut spans = match row {
            PickerRow::All => vec![
                Span::raw(check(selection == Selection::All)),
                Span::raw("All calendars"),
            ],
            PickerRow::Group(g) => vec![
                Span::raw(check(selection == Selection::Group(g))),
                Span::raw(state.groups[g].name.clone()),
                Span::styled("  group", theme.muted()),
            ],
            PickerRow::Calendar(c) => {
                let calendar = &state.calendars[c];
                if account != Some(calendar.account_id.as_str()) {
                    account = Some(calendar.account_id.as_str());
                    lines.push(Line::from(""));
                    let name = state.account_name(&calendar.account_id);
                    lines.push(Line::styled(name.to_owned(), theme.bold()));
                }
                vec![
                    Span::raw(check(state.visibility.shown(calendar))),
                    dot(state, &calendar.id),
                    Span::raw(format!(" {}", calendar.name)),
                ]
            }
        };
        spans.insert(0, Span::raw(" "));
        if i == selected {
            cursor_line = lines.len();
            spans = spans
                .into_iter()
                .map(|s| s.patch_style(theme.selected()))
                .collect();
        }
        lines.push(Line::from(spans));
    }
    let height = (lines.len() as u16 + 2).min(frame.area().height.saturating_sub(2));
    let (rect, block) = popup(frame, theme, 52, height, "Calendars shown");
    let block = block.title_bottom(Line::styled(
        " ↑↓ choose · Space show/hide · Esc close ",
        theme.muted(),
    ));
    scrolled_list(frame, rect, block, lines, cursor_line);
}

/// The themes, on the right so the view shows each one as it's selected.
fn themes(frame: &mut Frame, state: &State, selected: usize) {
    let theme = &state.theme;
    let mut lines = Vec::new();
    for (i, entry) in state.themes.iter().enumerate() {
        let (name, note) = match (&entry.theme, &entry.source) {
            (Ok(t), Source::BuiltIn) => (t.name.clone(), String::new()),
            (Ok(t), Source::File(_)) => (t.name.clone(), "  yours".to_owned()),
            (Err(_), _) => (entry.id.clone(), "  ⚠ can't be read".to_owned()),
        };
        let mut spans = vec![
            Span::raw(if entry.id == theme.id { " ● " } else { "   " }),
            Span::raw(name),
            Span::styled(note, theme.muted()),
        ];
        if i == selected {
            spans = spans
                .into_iter()
                .map(|s| s.patch_style(theme.selected()))
                .collect();
        }
        lines.push(Line::from(spans));
    }
    let area = frame.area();
    let width = 40.min(area.width);
    let height = (lines.len() as u16 + 2).min(area.height.saturating_sub(2));
    let rect = Rect::new(
        area.right() - width,
        area.y + 1,
        width,
        height.min(area.height.saturating_sub(1)),
    );
    let block = popup_block(frame, theme, rect, "Theme").title_bottom(Line::styled(
        " ↑↓ try · Enter keep · Esc back ",
        theme.muted(),
    ));
    scrolled_list(frame, rect, block, lines, selected);
}

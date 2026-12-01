//! An event's details: in a popup (Enter), or in the pane beside the day,
//! week or agenda on wide terminals.

use calendar_core::{EventTiming, Occurrence};
use chrono::Duration;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::{dot, frame_block, title};
use crate::show;
use crate::tui::state::State;

/// "Sat 14 Nov 2026, 09:30–10:00", "Sat 14 – Mon 16 Nov 2026, all day", …
pub fn when(o: &Occurrence, state: &State) -> String {
    when_timing(&o.timing, &state.tz)
}

pub fn when_timing(timing: &EventTiming, tz: &chrono_tz::Tz) -> String {
    if let EventTiming::AllDay {
        start_date,
        end_date,
    } = *timing
    {
        let last = end_date - Duration::days(1);
        return if last <= start_date {
            format!("{}, all day", start_date.format("%a %-d %b %Y"))
        } else {
            format!(
                "{} – {}, all day",
                start_date.format("%a %-d %b"),
                last.format("%a %-d %b %Y")
            )
        };
    }
    let bounds = timing.bounds(tz);
    let (start, end) = (
        bounds.start.with_timezone(tz).naive_local(),
        bounds.end.with_timezone(tz).naive_local(),
    );
    if start.date() == end.date()
        || end
            == (start.date() + Duration::days(1))
                .and_hms_opt(0, 0, 0)
                .unwrap_or(end)
    {
        format!(
            "{}, {}–{}",
            start.format("%a %-d %b %Y"),
            start.format("%H:%M"),
            end.format("%H:%M")
        )
    } else {
        format!(
            "{} – {}",
            start.format("%a %-d %b %H:%M"),
            end.format("%a %-d %b %Y %H:%M")
        )
    }
}

fn minutes(m: u32) -> String {
    match m {
        0 => "at the start".to_owned(),
        m if m % 1440 == 0 => format!("{} d", m / 1440),
        m if m % 60 == 0 => format!("{} h", m / 60),
        m => format!("{m} min"),
    }
}

/// The title, then a line per detail the event has, then its description.
pub fn lines(state: &State, o: &Occurrence) -> Vec<Line<'static>> {
    let theme = &state.theme;
    let label = |name: &str| Span::styled(format!("{name:<11}"), theme.muted());
    let mut lines = vec![
        Line::from(vec![
            dot(state, &o.calendar_id),
            Span::raw(" "),
            Span::styled(title(o).to_owned(), theme.bold()),
        ]),
        Line::from(""),
        Line::from(vec![label("When"), Span::raw(when(o, state))]),
    ];
    if let Some(rule) = &o.rrule {
        lines.push(Line::from(vec![
            label("Repeats"),
            Span::raw(show::repeat_text(rule)),
        ]));
    }
    if let Some(c) = state.calendar(&o.calendar_id) {
        lines.push(Line::from(vec![
            label("Calendar"),
            dot(state, &c.id),
            Span::raw(format!(" {}", c.name)),
        ]));
    }
    if !o.location.trim().is_empty() {
        lines.push(Line::from(vec![
            label("Where"),
            Span::raw(o.location.trim().to_owned()),
        ]));
    }
    if !o.reminders.is_empty() {
        let list: Vec<_> = o.reminders.iter().map(|&m| minutes(m)).collect();
        let text = if o.reminders == [0] {
            list.join(", ")
        } else {
            format!("{} before", list.join(", "))
        };
        lines.push(Line::from(vec![label("Reminders"), Span::raw(text)]));
    }
    if let Some(note) = show::status_note(o.sync_status) {
        lines.push(Line::from(vec![label("Sync"), Span::raw(note)]));
    }
    if !o.description.trim().is_empty() {
        lines.push(Line::from(""));
        lines.extend(
            o.description
                .trim()
                .lines()
                .map(|l| Line::from(l.to_owned())),
        );
    }
    lines
}

pub fn popup(frame: &mut Frame, state: &State, o: &Occurrence) {
    let theme = &state.theme;
    let (rect, block) = super::popup(frame, theme, 70, 16, "Event");
    frame.render_widget(
        Paragraph::new(lines(state, o))
            .block(block.title_bottom(Line::styled(
                " e edit · x delete · Esc close ",
                theme.muted(),
            )))
            .wrap(Wrap { trim: false }),
        rect,
    );
}

/// The pane beside a view: the selected event, or a word on what to do.
pub fn pane(frame: &mut Frame, state: &State, area: Rect, o: Option<&Occurrence>) {
    let theme = &state.theme;
    let block = frame_block(theme).title(Span::styled(" Event ", theme.accent()));
    let content = match o {
        Some(o) => lines(state, o),
        None => vec![Line::styled("No event selected.", theme.muted())],
    };
    frame.render_widget(
        Paragraph::new(content)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

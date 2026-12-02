//! What the views show, drawn on ratatui's test terminal at a wide size
//! (120×40) and at 80×24.

use super::super::state::{CalendarList, DayHours, Effect, Msg};
use super::*;
use calendar_core::{Calendar, EventTiming, SyncStatus};
use chrono::{NaiveDate, NaiveDateTime};
use chrono_tz::Tz;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Color, Modifier};

fn tz() -> Tz {
    "America/Toronto".parse().unwrap()
}

fn date(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn timed(title: &str, start: &str, minutes: i64) -> Occurrence {
    let start = calendar_core::timing::resolve_local(
        &tz(),
        NaiveDateTime::parse_from_str(start, "%Y-%m-%d %H:%M").unwrap(),
    );
    Occurrence {
        id: title.into(),
        event_id: title.into(),
        series_id: None,
        recurrence_id: None,
        calendar_id: "work".into(),
        title: title.into(),
        description: "Bring the card.".into(),
        location: "Main St".into(),
        timing: EventTiming::Zoned {
            start,
            end: start + Duration::minutes(minutes),
            time_zone: tz(),
        },
        rrule: None,
        reminders: vec![60],
        sync_status: SyncStatus::PendingSync,
        revision: 1,
    }
}

fn all_day(title: &str, first: &str, days: i64) -> Occurrence {
    let mut o = timed(title, &format!("{first} 00:00"), 60);
    o.timing = EventTiming::AllDay {
        start_date: date(first),
        end_date: date(first) + Duration::days(days),
    };
    o.calendar_id = "home".into();
    o.location = String::new();
    o.sync_status = SyncStatus::Saved;
    o
}

fn calendars() -> Vec<Calendar> {
    let calendar = |id: &str, name: &str, color: &str| Calendar {
        id: id.into(),
        account_id: "a".into(),
        name: name.into(),
        color: color.into(),
        read_only: false,
    };
    vec![
        calendar("work", "Work", "#1971c2"),
        calendar("home", "Home", "#c9a3f7"),
    ]
}

/// A state on `today` with `events` loaded.
fn state_with(today: &str, events: Vec<Occurrence>) -> State {
    let (mut state, effects) = State::new(tz(), date(today));
    let (generation, start, end) = effects
        .iter()
        .find_map(|e| match e {
            Effect::Load {
                generation,
                start,
                end,
            } => Some((*generation, *start, *end)),
            _ => None,
        })
        .unwrap();
    // Wide enough for every view's first load.
    let _ = (start, end);
    state.update(Msg::Loaded {
        generation,
        range: (start - Duration::days(60), end + Duration::days(60)),
        result: Ok(events),
    });
    state.update(Msg::Calendars(Box::new(CalendarList {
        calendars: calendars(),
        ..Default::default()
    })));
    state
}

fn state() -> State {
    state_with("2026-11-14", vec![timed("Dentist", "2026-11-17 14:00", 45)])
}

fn render(state: &State, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| draw(f, state)).unwrap();
    terminal.backend().buffer().clone()
}

fn text(buffer: &Buffer) -> String {
    let area = buffer.area;
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn screen(state: &State, width: u16, height: u16) -> String {
    text(&render(state, width, height))
}

/// The first line of `screen` containing `needle`.
fn line_with<'a>(screen: &'a str, needle: &str) -> &'a str {
    screen
        .lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no “{needle}” in\n{screen}"))
}

fn press(state: &mut State, c: char) {
    key(state, KeyCode::Char(c));
}

fn key(state: &mut State, code: KeyCode) {
    state.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

#[test]
fn every_view_draws_its_events() {
    let mut state = state();
    let month = screen(&state, 120, 40);
    assert!(month.contains("November 2026"), "{month}");
    assert!(month.contains("14:00 Dentist"), "{month}");
    press(&mut state, 'w');
    press(&mut state, ']');
    let week = screen(&state, 120, 30);
    assert!(week.contains("16 – 22 Nov 2026 · week 47"), "{week}");
    assert!(week.contains("Tue 17"), "{week}");
    assert!(line_with(&week, "14:00").contains("Dentist"), "{week}");
    press(&mut state, 't');
    press(&mut state, 'a');
    let agenda = screen(&state, 120, 30);
    let row = line_with(&agenda, "Dentist");
    assert!(
        row.contains("Tue 17 Nov") && row.contains("14:00"),
        "{agenda}"
    );
    // Tiny terminals don't crash.
    for view in ['m', 'w', 'd', 'a'] {
        press(&mut state, view);
        screen(&state, 20, 5);
        screen(&state, 1, 1);
    }
}

#[test]
fn details_help_and_the_form_draw_over_the_view() {
    let mut state = state();
    press(&mut state, 'a');
    key(&mut state, KeyCode::Enter);
    let details = screen(&state, 100, 30);
    assert!(
        details.contains("Tue 17 Nov 2026, 14:00–14:45"),
        "{details}"
    );
    assert!(details.contains("1 h before"));
    assert!(details.contains("Bring the card."));
    press(&mut state, 'q');
    // ? lists every command, with its key.
    press(&mut state, '?');
    let palette = screen(&state, 100, 30);
    assert!(palette.contains(" Commands "), "{palette}");
    let row = line_with(&palette, "New event");
    assert!(row.contains("Event") && row.contains(" n │"), "{palette}");
    key(&mut state, KeyCode::Esc);
    press(&mut state, 'n');
    let form = screen(&state, 100, 30);
    assert!(form.contains("New event"), "{form}");
    assert!(form.contains("‹ ● Work ›"), "{form}");
}

#[test]
fn the_form_reads_back_the_event_and_shows_a_month_for_the_date() {
    let mut state = state();
    press(&mut state, 'n');
    for c in "Dentist".chars() {
        press(&mut state, c);
    }
    key(&mut state, KeyCode::Tab); // the date: today, Sat 14 Nov
    let shown = screen(&state, 120, 30);
    assert!(shown.contains("November 2026"), "the little month: {shown}");
    assert!(shown.contains("Sat 14 Nov 2026, all day · Work"), "{shown}");
    assert!(
        shown.contains("←→ day · ↑↓ week") && shown.contains("Enter choose"),
        "{shown}"
    );
    key(&mut state, KeyCode::Down); // a week later
    key(&mut state, KeyCode::Tab);
    for c in "2pm".chars() {
        press(&mut state, c);
    }
    let shown = screen(&state, 120, 30);
    assert!(
        shown.contains("Sat 21 Nov 2026, 14:00–15:00 · Work"),
        "{shown}"
    );
    assert!(
        !shown.contains("Home today"),
        "only while the date is focused"
    );
    // The time shows the times around it, the chosen one highlighted.
    let shown = screen(&state, 120, 30);
    let list = |screen: &str, first: &str, last: &str| {
        let lines: Vec<&str> = screen.lines().collect();
        let a = lines.iter().position(|l| l.contains(first)).unwrap();
        let b = lines.iter().position(|l| l.contains(last)).unwrap();
        b - a
    };
    assert!(shown.contains(" Time "), "{shown}");
    assert_eq!(list(&shown, "13:15", "14:45"), 6, "{shown}");
    key(&mut state, KeyCode::Up);
    let shown = screen(&state, 120, 30);
    assert!(shown.contains("14:15–15:15"), "{shown}");
    assert!(
        shown.contains("15:00") && !shown.contains("13:15"),
        "it moves: {shown}"
    );
    // The length lists the usual lengths.
    key(&mut state, KeyCode::Enter);
    let shown = screen(&state, 120, 30);
    assert!(
        shown.contains(" Length ") && shown.contains("1h30m"),
        "{shown}"
    );
    key(&mut state, KeyCode::BackTab);
    for _ in 0..5 {
        key(&mut state, KeyCode::Backspace);
    }
    for c in "2pmx".chars() {
        press(&mut state, c);
    }
    assert!(screen(&state, 120, 30).contains("“2pmx” is not a time"));
}

#[test]
fn editing_and_deleting_draw_their_questions() {
    let mut state = state();
    press(&mut state, 'a');
    press(&mut state, 'e');
    let form = screen(&state, 100, 30);
    assert!(form.contains("Change event"), "{form}");
    assert!(form.contains("Dentist") && form.contains("45m"), "{form}");
    key(&mut state, KeyCode::Esc);
    press(&mut state, 'x');
    let ask = screen(&state, 100, 30);
    assert!(
        ask.contains("Delete event") && ask.contains("y    Delete it"),
        "{ask}"
    );
    press(&mut state, 'n');
    // A repeating event asks which occurrences.
    if let Some(event) = state.events.first_mut() {
        event.series_id = Some("s".into());
    }
    press(&mut state, 'x');
    let ask = screen(&state, 100, 30);
    assert!(ask.contains("Delete a repeating event"), "{ask}");
    assert!(
        ask.contains("f    Delete this and the following ones"),
        "{ask}"
    );
}

#[test]
fn the_picker_lists_calendars_by_account() {
    let mut state = state();
    state.update(Msg::Calendars(Box::new(CalendarList {
        calendars: vec![calendars().remove(0)],
        accounts: vec![calendar_core::Account {
            id: "a".into(),
            name: "Nextcloud".into(),
            provider: calendar_core::ProviderKind::Caldav,
        }],
        ..Default::default()
    })));
    press(&mut state, 'c');
    let shown = screen(&state, 100, 30);
    assert!(shown.contains("Calendars shown"), "{shown}");
    assert!(shown.contains("[x] All calendars"), "{shown}");
    assert!(shown.contains("Nextcloud"), "{shown}");
    assert!(shown.contains("[x] ● Work"), "{shown}");
    for _ in 0..2 {
        press(&mut state, 'j');
    }
    press(&mut state, ' ');
    let shown = screen(&state, 100, 30);
    assert!(shown.contains("[ ] ● Work"), "{shown}");
    assert!(shown.contains("[ ] All calendars"), "{shown}");
    press(&mut state, 'c');
    let shown = screen(&state, 100, 30);
    assert!(shown.contains("1 calendar hidden (c)"), "{shown}");
    assert!(!shown.contains("Dentist"), "{shown}");
}

const LONG: &str = "Réunion très importante avec l’équipe 会議 🎉 et bien plus encore";

/// December 2026: a trip from Sunday 13 to Saturday 19 (so across the
/// week edge when weeks start on Monday), a crowded Tuesday 15, two
/// events at 19:00 that overlap, and a long title with accents and wide
/// characters.
fn december() -> State {
    let mut events = vec![
        all_day("New York trip", "2026-12-13", 7),
        all_day("Christmas Day", "2026-12-25", 1),
        timed("Flames @ Sabres", "2026-12-15 19:00", 180),
        timed("Dinner", "2026-12-15 19:00", 60),
        timed("Call home", "2026-12-15 19:30", 90),
        timed(LONG, "2026-12-15 08:00", 60),
        timed("Standup", "2026-12-15 09:30", 15),
        timed("Lunch", "2026-12-15 12:00", 60),
        timed("Review", "2026-12-15 15:00", 30),
    ];
    events.sort_by_key(|o| o.timing.bounds(&tz()).start);
    let mut state = state_with("2026-12-01", events);
    // Tuesday 15, two weeks after Tuesday 1.
    for _ in 0..2 {
        key(&mut state, KeyCode::Down);
    }
    assert_eq!(state.day, date("2026-12-15"));
    state
}

#[test]
fn the_month_shows_bands_crowded_days_and_long_titles() {
    let state = december();
    for (width, height) in [(120, 40), (80, 24)] {
        let shown = screen(&state, width, height);
        // Weeks needed: Nov 30 to Jan 3, five rows.
        assert!(
            shown.contains("Nov 30") && shown.contains("Jan 1"),
            "{shown}"
        );
        assert!(
            !shown.contains("Jan 4") && !shown.contains("Nov 23"),
            "{shown}"
        );
        // The trip: from Sunday 13, going on (▸); then again from Monday (◂).
        assert!(
            shown.contains('▸') && shown.contains("◂New York trip"),
            "{shown}"
        );
        assert!(
            shown.contains("+") && shown.contains("more"),
            "the crowded 15th: {shown}"
        );
    }
    // Wide: the long title is cut with an ellipsis inside its cell.
    let wide = screen(&state, 120, 40);
    assert!(line_with(&wide, "Réunion").contains('…'), "{wide}");
}

#[test]
fn the_selected_date_and_today_look_different() {
    let mut state = december();
    state.theme = crate::theme::Library::new(None)
        .load("quiet-grid", crate::theme::Depth::True)
        .unwrap();
    let buffer = render(&state, 120, 40);
    let screen = text(&buffer);
    let find = |needle: &str| -> (u16, u16) {
        for (y, line) in screen.lines().enumerate() {
            if let Some(byte) = line.find(needle) {
                let x = line[..byte].chars().count();
                return (x as u16, y as u16);
            }
        }
        panic!("no {needle}")
    };
    let (x, y) = find(" 15 ");
    let selected = &buffer[(x + 1, y)];
    assert_eq!(selected.bg, Color::Rgb(0xf5, 0xb8, 0x3d), "filled");
    // Today, the 1st: underlined, not filled.
    let lines: Vec<&str> = screen.lines().collect();
    let row = lines.iter().position(|l| l.contains("Nov 30")).unwrap();
    let x = lines[row].chars().position(|c| c == '1').unwrap();
    let today = &buffer[(x as u16, row as u16)];
    assert!(today.modifier.contains(Modifier::UNDERLINED), "{today:?}");
    assert_ne!(today.bg, Color::Rgb(0xf5, 0xb8, 0x3d));
}

#[test]
fn the_day_timeline_shows_overlaps_and_a_pane_when_wide() {
    let mut state = december();
    state.day_hours = DayHours::Full;
    press(&mut state, 'd');
    // On the 15th: the trip (all day), then by start.
    let order: Vec<String> = state
        .on_day(state.day)
        .iter()
        .map(|(o, _)| o.title.clone())
        .collect();
    assert_eq!(order[0], "New York trip");
    // Select "Dinner", one of the overlapping 19:00 events.
    let dinner = order.iter().position(|t| t == "Dinner").unwrap();
    for _ in 0..dinner {
        key(&mut state, KeyCode::Down);
    }
    assert_eq!(state.selected_event().unwrap().title, "Dinner");

    let wide = screen(&state, 120, 40);
    assert!(
        wide.contains("All day") && wide.contains("New York trip (day 3/7)"),
        "{wide}"
    );
    let seven = line_with(&wide, "19:00 Flames");
    assert!(seven.contains("Dinner"), "side by side: {wide}");
    assert!(
        line_with(&wide, "Call home").contains("19:30") || wide.contains("19:30 Call"),
        "{wide}"
    );
    assert!(wide.contains(" Event "), "the pane: {wide}");
    assert!(
        wide.contains("● Dinner") && wide.contains("19:00–20:00"),
        "the pane shows Dinner: {wide}"
    );

    // 80×24: no pane, and the timeline scrolls to keep Dinner in view.
    let narrow = screen(&state, 80, 24);
    assert!(!narrow.contains(" Event "), "{narrow}");
    assert!(narrow.contains("Dinner"), "{narrow}");
    assert!(
        !narrow.contains("02:00"),
        "scrolled past the night: {narrow}"
    );
    // The whole day, evenly: hours two rows apart (scrolling).
    let labels: Vec<usize> = wide
        .lines()
        .enumerate()
        .filter(|(_, l)| l.chars().skip(4).take(3).collect::<String>() == ":00")
        .map(|(i, _)| i)
        .collect();
    assert!(
        labels.windows(2).all(|w| w[1] - w[0] == 2),
        "even: {labels:?}\n{wide}"
    );
    // Resizing keeps the selection.
    state.update(Msg::Resized);
    assert_eq!(state.selected_event().unwrap().title, "Dinner");
    // H: working hours, widened to the evening's events.
    state.update(Msg::Key(KeyEvent::new(
        KeyCode::Char('H'),
        KeyModifiers::SHIFT,
    )));
    let work = screen(&state, 120, 40);
    assert!(work.contains("08:00") && work.contains("21:00"), "{work}");
    assert!(!work.contains("06:00"), "{work}");
    assert!(work.contains("Working hours, 08:00–18:00"), "{work}");
    // Every hour has the same rows, and the hours fill the height: the
    // rows left over show more hours.
    let labels: Vec<usize> = work
        .lines()
        .enumerate()
        .filter(|(_, l)| l.chars().skip(4).take(3).collect::<String>() == ":00")
        .map(|(i, _)| i)
        .collect();
    assert!(labels.len() >= 10, "{work}");
    assert!(
        labels.windows(2).all(|w| w[1] - w[0] == 2),
        "even: {labels:?}\n{work}"
    );
    assert!(*labels.last().unwrap() >= 36, "fills: {labels:?}\n{work}");
    // And each hour starts on its label: lunch, 12:00–13:00, stays above 13:00.
    let lunch = work
        .lines()
        .position(|l| l.contains("12:00 Lunch"))
        .unwrap();
    let one = work.lines().position(|l| l.contains("13:00")).unwrap();
    assert!(lunch < one, "{work}");
    // i hides the pane.
    press(&mut state, 'i');
    assert!(!screen(&state, 120, 40).contains(" Event "));
}

#[test]
fn the_week_timeline_has_a_band_row_and_seven_days() {
    let mut state = december();
    press(&mut state, 'w');
    for (width, height) in [(120, 40), (80, 24)] {
        let shown = screen(&state, width, height);
        for day in ["Mon 14", "Tue 15", "Sun 20"] {
            assert!(shown.contains(day), "{day}: {shown}");
        }
        assert!(
            shown.contains("All day") && shown.contains("◂New York"),
            "{shown}"
        );
    }
}

#[test]
fn the_agenda_starts_at_the_selected_date_with_aligned_columns() {
    let mut state = december();
    press(&mut state, 'a');
    assert_eq!(state.agenda_start, date("2026-12-15"));
    let wide = screen(&state, 120, 40);
    let trip = line_with(&wide, "New York trip (day 3/7)");
    assert!(
        trip.contains("Tue 15 Dec") && trip.contains("All day"),
        "{wide}"
    );
    // Titles line up: the time column has one width.
    let dinner = line_with(&wide, "Dinner");
    let standup = line_with(&wide, "Standup");
    assert_eq!(
        dinner.chars().position(|c| c == 'D'),
        standup.chars().position(|c| c == 'S'),
        "{wide}"
    );
    assert!(wide.contains(" Event "), "the preview: {wide}");
    // Narrow: no preview; date, time and title stay.
    let narrow = screen(&state, 80, 24);
    assert!(!narrow.contains(" Event "), "{narrow}");
    assert!(
        line_with(&narrow, "New York trip").contains("All day"),
        "{narrow}"
    );
    assert!(line_with(&narrow, "Réunion").contains('…'), "{narrow}");
}

#[test]
fn every_theme_draws_every_view() {
    let library = crate::theme::Library::new(None);
    let mut state = december();
    for (id, _) in crate::theme::BUILT_IN {
        for depth in [
            crate::theme::Depth::True,
            crate::theme::Depth::Ansi256,
            crate::theme::Depth::None,
        ] {
            state.theme = library.load(id, depth).unwrap();
            for view in ['m', 'w', 'd', 'a'] {
                press(&mut state, view);
                let shown = screen(&state, 100, 30);
                let expected = if view == 'm' { "more" } else { "Standup" };
                assert!(shown.contains(expected), "{id} {view}: {shown}");
            }
        }
    }
}

#[test]
fn the_theme_picker_previews_on_the_right() {
    let mut state = december();
    state.themes = crate::theme::Library::new(None).entries(crate::theme::Depth::True);
    press(&mut state, 'T');
    let shown = screen(&state, 120, 40);
    assert!(
        shown.contains(" Theme ") && shown.contains("● Terminal"),
        "{shown}"
    );
    key(&mut state, KeyCode::Down);
    assert_eq!(state.theme.id, "quiet-grid", "previewed");
    assert!(screen(&state, 120, 40).contains("Quiet Grid"));
    key(&mut state, KeyCode::Esc);
    assert_eq!(state.theme.id, "terminal", "back");
}

/// Prints the views of [`december`] in a theme, to look at them:
/// `UCAL_THEME=paper-ledger cargo test -p ucal -- --ignored --nocapture show_views`.
#[test]
#[ignore = "for looking"]
fn show_views() {
    let mut state = december();
    let id = std::env::var("UCAL_THEME").unwrap_or_else(|_| "terminal".into());
    state.theme = crate::theme::Library::new(None)
        .load(&id, crate::theme::Depth::True)
        .unwrap();
    for (width, height) in [(120, 36), (80, 24)] {
        for view in ['m', 'a', 'd', 'w'] {
            press(&mut state, view);
            println!("{}\n", screen(&state, width, height));
        }
    }
}

/// Drawing time with the simulated datasets, as the desktop app's
/// benchmark uses. Run with
/// `cargo test --release -p ucal -- --ignored --nocapture drawing_time`.
#[test]
#[ignore = "benchmark"]
fn drawing_time() {
    use calendar_core::sim::{self, DatasetOptions};
    use calendar_storage::Store;
    use std::time::Instant;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let anchor = NaiveDate::from_ymd_opt(2026, 6, 15).unwrap();
    println!("| events | view | occurrences loaded | p50 ms | p95 ms | max ms |");
    println!("|---:|---|---:|---:|---:|---:|");
    for size in [100, 1_000, 5_000] {
        let data = sim::generate(&DatasetOptions {
            seed: sim::DEFAULT_SEED,
            event_count: size,
            anchor,
            time_zone: tz(),
        });
        let (mut state, effects) = State::new(tz(), anchor);
        let Some(Effect::Load {
            generation,
            start,
            end,
        }) = effects
            .into_iter()
            .find(|e| matches!(e, Effect::Load { .. }))
        else {
            panic!("loads")
        };
        let events = runtime.block_on(async {
            let store = Store::open_in_memory().await.unwrap();
            store
                .replace_all(&data.accounts, &data.calendars, &data.events)
                .await
                .unwrap();
            store
                .query_range(super::super::range(&tz(), start, end), tz())
                .await
                .unwrap()
        });
        let loaded = events.len();
        state.update(Msg::Loaded {
            generation,
            range: (start, end),
            result: Ok(events),
        });
        state.update(Msg::Calendars(Box::new(CalendarList {
            calendars: data.calendars.clone(),
            ..Default::default()
        })));
        let mut terminal = Terminal::new(TestBackend::new(200, 60)).unwrap();
        for view in ['m', 'w', 'd', 'a'] {
            press(&mut state, view);
            let mut samples: Vec<f64> = (0..40)
                .map(|i| {
                    // Move each time, as a person paging through would.
                    press(&mut state, if i % 2 == 0 { 'l' } else { 'h' });
                    let t = Instant::now();
                    terminal.draw(|f| draw(f, &state)).unwrap();
                    t.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            samples.sort_by(f64::total_cmp);
            let at = |q: f64| samples[((samples.len() - 1) as f64 * q) as usize];
            println!(
                "| {size} | {view} | {loaded} | {:.2} | {:.2} | {:.2} |",
                at(0.5),
                at(0.95),
                samples[samples.len() - 1]
            );
        }
    }
}

/// Pictures of the views, for the docs and for review: SVG files in
/// `$UCAL_SHOTS` (convert them with ImageMagick). The terminal's own
/// colours are shown with Konsole's Breeze scheme. Run with
/// `UCAL_SHOTS=/tmp/shots cargo test -p ucal -- --ignored screenshots`.
#[test]
#[ignore = "pictures"]
fn screenshots() {
    let Some(dir) = std::env::var_os("UCAL_SHOTS").map(std::path::PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let library = crate::theme::Library::new(None);
    let shots: [(&str, u16, u16); 5] = [
        ("terminal", 120, 36),
        ("quiet-grid", 120, 36),
        ("paper-ledger", 120, 36),
        ("linked-panes", 120, 36),
        ("terminal", 80, 24),
    ];
    for (id, width, height) in shots {
        let mut state = december();
        state.theme = library.load(id, crate::theme::Depth::True).unwrap();
        // Dinner selected in the day and week, as someone browsing would.
        for (view, name) in [('m', "month"), ('a', "agenda"), ('d', "day"), ('w', "week")] {
            press(&mut state, view);
            if matches!(view, 'd' | 'w') {
                let dinner = state
                    .on_day(state.day)
                    .iter()
                    .position(|(o, _)| o.title == "Dinner")
                    .unwrap();
                while state.selected < dinner {
                    key(&mut state, KeyCode::Down);
                }
            }
            let svg = to_svg(&render(&state, width, height));
            let file = dir.join(format!("{id}-{name}-{width}x{height}.svg"));
            std::fs::write(file, svg).unwrap();
        }
        // The palette with a few letters typed, and the form picking a date.
        press(&mut state, 'm');
        press(&mut state, ':');
        for c in "we".chars() {
            press(&mut state, c);
        }
        let file = dir.join(format!("{id}-palette-{width}x{height}.svg"));
        std::fs::write(file, to_svg(&render(&state, width, height))).unwrap();
        key(&mut state, KeyCode::Esc);
        press(&mut state, 'n');
        for c in "Dentist".chars() {
            press(&mut state, c);
        }
        key(&mut state, KeyCode::Tab);
        key(&mut state, KeyCode::Right);
        key(&mut state, KeyCode::Right);
        let file = dir.join(format!("{id}-form-{width}x{height}.svg"));
        std::fs::write(file, to_svg(&render(&state, width, height))).unwrap();
        key(&mut state, KeyCode::Enter);
        for c in "2pm".chars() {
            press(&mut state, c);
        }
        key(&mut state, KeyCode::Up);
        let file = dir.join(format!("{id}-time-{width}x{height}.svg"));
        std::fs::write(file, to_svg(&render(&state, width, height))).unwrap();
        key(&mut state, KeyCode::Esc);
    }
}

/// Konsole's Breeze colours, for themes using the terminal's own.
fn rgb(color: Color, foreground: bool) -> String {
    let named = |c: Color| -> Option<&str> {
        Some(match c {
            Color::Reset => {
                if foreground {
                    "#fcfcfc"
                } else {
                    "#232627"
                }
            }
            Color::Black => "#232627",
            Color::Red => "#ed1515",
            Color::Green => "#11d116",
            Color::Yellow => "#f67400",
            Color::Blue => "#1d99f3",
            Color::Magenta => "#9b59b6",
            Color::Cyan => "#1abc9c",
            Color::Gray => "#fcfcfc",
            Color::DarkGray => "#7f8c8d",
            Color::LightRed => "#c0392b",
            Color::LightGreen => "#1cdc9a",
            Color::LightYellow => "#fdbc4b",
            Color::LightBlue => "#3daee9",
            Color::LightMagenta => "#8e44ad",
            Color::LightCyan => "#16a085",
            Color::White => "#ffffff",
            _ => return None,
        })
    };
    match color {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Indexed(n) => {
            let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            match n {
                16..=231 => {
                    let n = n - 16;
                    format!(
                        "#{:02x}{:02x}{:02x}",
                        level(n / 36),
                        level(n / 6 % 6),
                        level(n % 6)
                    )
                }
                232..=255 => {
                    let g = 8 + 10 * (n - 232);
                    format!("#{g:02x}{g:02x}{g:02x}")
                }
                _ => named(Color::Reset).unwrap().to_owned(),
            }
        }
        c => named(c).unwrap_or("#fcfcfc").to_owned(),
    }
}

fn to_svg(buffer: &Buffer) -> String {
    const W: f64 = 9.6;
    const H: f64 = 20.0;
    let area = buffer.area;
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\">\n",
        f64::from(area.width) * W,
        f64::from(area.height) * H
    );
    out += &format!(
        "<rect width=\"100%\" height=\"100%\" fill=\"{}\"/>\n",
        rgb(Color::Reset, false)
    );
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    for y in 0..area.height {
        for x in 0..area.width {
            let cell = &buffer[(x, y)];
            let (mut fg, mut bg) = (cell.fg, cell.bg);
            if cell.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut fg, &mut bg);
                // Reverse video of the defaults.
                if fg == Color::Reset {
                    fg = Color::Black;
                }
                if bg == Color::Reset {
                    bg = Color::Gray;
                }
            }
            let (px, py) = (f64::from(x) * W, f64::from(y) * H);
            if bg != Color::Reset {
                out += &format!(
                    "<rect x=\"{px}\" y=\"{py}\" width=\"{W}\" height=\"{H}\" fill=\"{}\"/>\n",
                    rgb(bg, false)
                );
            }
            let symbol = cell.symbol();
            if symbol.trim().is_empty() {
                continue;
            }
            let wide = layout::width(symbol) > 1;
            let font = if wide {
                "Droid Sans Fallback"
            } else {
                "DejaVu Sans Mono"
            };
            let mut attributes = String::new();
            if cell.modifier.contains(Modifier::BOLD) {
                attributes += " font-weight=\"bold\"";
            }
            if cell.modifier.contains(Modifier::DIM) {
                attributes += " opacity=\"0.6\"";
            }
            out += &format!(
                "<text x=\"{px}\" y=\"{}\" font-family=\"{font}\" font-size=\"16\" fill=\"{}\"{attributes}>{}</text>\n",
                py + 15.0,
                rgb(fg, true),
                escape(symbol)
            );
            if cell.modifier.contains(Modifier::UNDERLINED) {
                out += &format!(
                    "<rect x=\"{px}\" y=\"{}\" width=\"{W}\" height=\"1.5\" fill=\"{}\"/>\n",
                    py + 18.0,
                    rgb(fg, true)
                );
            }
        }
    }
    out + "</svg>\n"
}

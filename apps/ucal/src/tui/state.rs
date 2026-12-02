//! What the full-screen view shows, and how keys change it.
//!
//! No terminal and no database here. [`State::update`] takes a [`Msg`]
//! (a key, a query result, a sync report) and returns [`Effect`]s, the
//! work to do next, which `tui/mod.rs` carries out in the background. So
//! every key can be tested without a terminal, and nothing here waits.

use std::collections::{HashMap, HashSet};

use calendar_core::{Account, Calendar, CalendarEvent, EventDraft, Occurrence, SyncStatus};
use calendar_storage::AccountStatus;
use calendar_sync::SyncEvent;
use chrono::{Duration, Months, NaiveDate, Timelike, Weekday};
use chrono_tz::Tz;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::commands::{self, Command, Run};
use super::layout;
use crate::show;
use crate::theme::{self, Theme};
use crate::visibility::{self, Group, Selection, Visibility};
use calendar_core::input::{format_length, parse_date, parse_length, parse_time_span};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Month,
    Week,
    Day,
    Agenda,
}

/// The agenda lists this many days from its first one.
pub const AGENDA_DAYS: i64 = 28;

/// Something that happened: a key, or the result of earlier work.
#[derive(Debug)]
pub enum Msg {
    Key(KeyEvent),
    Loaded {
        generation: u64,
        range: (NaiveDate, NaiveDate),
        result: Result<Vec<Occurrence>, String>,
    },
    Calendars(Box<CalendarList>),
    /// Which calendars are shown was saved (or not).
    VisibilitySaved(Result<(), String>),
    /// The chosen theme was saved in config.toml (or not).
    ThemeSaved(Result<(), String>),
    /// The choice of working hours or the whole day was saved (or not).
    DayHoursSaved(Result<(), String>),
    Statuses(Vec<AccountStatus>),
    Created(Result<Box<CalendarEvent>, String>),
    /// An edit was saved: the occurrence as it now appears.
    Updated(Result<Box<Occurrence>, String>),
    Deleted {
        title: String,
        /// Whether the event was on a server (so the deletion uploads).
        result: Result<bool, String>,
    },
    Found {
        generation: u64,
        result: Result<Vec<Occurrence>, String>,
    },
    Sync(SyncEvent),
    /// The terminal was resized: draw again, nothing else.
    Resized,
}

/// Calendars, and what the desktop app's settings say about them.
#[derive(Debug, Default)]
pub struct CalendarList {
    pub calendars: Vec<Calendar>,
    pub accounts: Vec<Account>,
    /// The desktop app's default calendar for new events.
    pub default: Option<String>,
    pub visibility: Visibility,
    pub groups: Vec<Group>,
    /// The hours the day and week timelines show (the desktop app's
    /// `dayHours`: working hours or the whole day).
    pub day_hours: DayHours,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DayHours {
    /// 08:00 to 18:00.
    Work,
    #[default]
    Full,
}

impl DayHours {
    pub fn from_setting(value: Option<&serde_json::Value>) -> Self {
        match value.and_then(|v| v.as_str()) {
            Some("work") => Self::Work,
            _ => Self::Full,
        }
    }

    /// The setting's value, as the desktop app writes it.
    pub fn setting(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Full => "full",
        }
    }

    /// First hour and the hour after the last.
    pub fn hours(self) -> (u32, u32) {
        match self {
            Self::Work => (8, 18),
            Self::Full => (0, 24),
        }
    }
}

/// Work for the event loop. Results come back as [`Msg`]s.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// Occurrences on the days `start..end`.
    Load {
        generation: u64,
        start: NaiveDate,
        end: NaiveDate,
    },
    Create(EventDraft),
    Update {
        /// The occurrence's id.
        id: String,
        draft: EventDraft,
        scope: Scope,
    },
    Delete {
        id: String,
        scope: Scope,
        title: String,
    },
    Search {
        generation: u64,
        text: String,
    },
    /// "Sync now": waiting retries become due, then a pass runs.
    SyncNow,
    /// A local change: the scheduler uploads it shortly.
    Changed,
    Statuses,
    Calendars,
    /// Save these choices of shown calendars (id → shown).
    SaveVisibility(HashMap<String, bool>),
    /// Save the timeline's hours (the desktop app's `dayHours` setting).
    SaveDayHours(DayHours),
    /// Save the theme `id` in config.toml in `dir`.
    SaveTheme {
        dir: std::path::PathBuf,
        id: String,
    },
    Quit,
}

/// Which events an edit or deletion applies to, as in the desktop app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// An event that doesn't repeat.
    Event,
    /// One occurrence of a repeating event.
    Occurrence,
    /// This occurrence and the later ones (the series is split here).
    Following,
    /// The whole series.
    Series,
}

#[derive(Debug)]
pub enum Overlay {
    None,
    Details(Box<Occurrence>),
    /// The command palette: what's typed, and the selected row of
    /// [`State::palette_items`].
    Palette {
        query: String,
        selected: usize,
    },
    Form(Box<Form>),
    /// Which occurrences of a repeating event to change or delete, or
    /// whether to delete an event that doesn't repeat.
    Choose(Choice),
    /// Which calendars are shown; the selected row of [`State::picker_rows`].
    Calendars(usize),
    /// The theme picker: the selected row of [`State::themes`], and the
    /// theme to go back to on Esc (the rows preview as they're selected).
    Themes {
        selected: usize,
        previous: Box<Theme>,
    },
}

/// A row of the calendar picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerRow {
    All,
    /// Index into [`State::groups`].
    Group(usize),
    /// Index into [`State::calendars`].
    Calendar(usize),
}

#[derive(Debug)]
pub struct Choice {
    pub event: Box<Occurrence>,
    /// What to do once chosen.
    pub action: Action,
}

impl Choice {
    /// Saving this changes the event's calendar.
    pub fn moves(&self) -> bool {
        matches!(&self.action, Action::Save(saved) if saved.0.calendar_id != self.event.calendar_id)
    }
}

#[derive(Debug)]
pub enum Action {
    /// Save this draft; the form comes back if the choice is cancelled.
    Save(Box<(EventDraft, Box<Form>)>),
    Delete,
}

/// The form for a new event, or for changing one.
#[derive(Debug, Default)]
pub struct Form {
    /// Text of each field; the calendar field uses `calendar` instead.
    pub values: [String; FIELDS.len()],
    pub focus: usize,
    /// Index into [`State::writable`].
    pub calendar: usize,
    pub error: Option<String>,
    pub saving: bool,
    /// The event being changed, with the date, time and length the form
    /// started with; `None` for a new event.
    pub editing: Option<(Box<Occurrence>, [String; 3])>,
}

pub const FIELDS: [&str; 6] = ["Title", "Date", "Time", "Length", "Calendar", "Location"];
const TITLE: usize = 0;
pub const DATE: usize = 1;
pub const TIME: usize = 2;
pub const LENGTH: usize = 3;
pub const CALENDAR: usize = 4;
const LOCATION: usize = 5;

#[derive(Debug, Default)]
pub struct Search {
    pub query: String,
    /// Typing the query (as opposed to browsing the results).
    pub editing: bool,
    /// `None` while searching.
    pub results: Option<Vec<Occurrence>>,
    pub selected: usize,
    generation: u64,
}

pub struct State {
    pub tz: Tz,
    pub today: NaiveDate,
    pub view: View,
    /// The selected day.
    pub day: NaiveDate,
    /// First day of the agenda.
    pub agenda_start: NaiveDate,
    /// The selected event among the day's (week, day) or the agenda's.
    pub selected: usize,
    pub calendars: Vec<Calendar>,
    pub accounts: Vec<Account>,
    pub default_calendar: Option<String>,
    pub visibility: Visibility,
    pub groups: Vec<Group>,
    /// Occurrences on the days `loaded`, in shown calendars.
    pub events: Vec<Occurrence>,
    /// All occurrences on the days `loaded`, hidden calendars included.
    all_events: Vec<Occurrence>,
    loaded: Option<(NaiveDate, NaiveDate)>,
    requested: Option<(NaiveDate, NaiveDate)>,
    /// Of the newest load; older results are dropped.
    generation: u64,
    pub overlay: Overlay,
    pub search: Option<Search>,
    /// Accounts syncing right now.
    pub syncing: HashSet<String>,
    /// Accounts with a problem to act on.
    pub attention: usize,
    /// One line for the status bar, until the next key.
    pub message: Option<String>,
    pub theme: Theme,
    /// The themes to choose from (`T`).
    pub themes: Vec<theme::Entry>,
    /// Where config.toml is; `None`: choices can't be saved.
    pub config_dir: Option<std::path::PathBuf>,
    pub week_start: Weekday,
    pub day_hours: DayHours,
    /// The details pane beside the day, week and agenda, when wide enough.
    pub show_pane: bool,
    /// An event just saved: selected again once the view has reloaded.
    follow: Option<String>,
}

fn add_months(day: NaiveDate, n: i32) -> NaiveDate {
    let months = Months::new(n.unsigned_abs());
    let moved = if n < 0 {
        day.checked_sub_months(months)
    } else {
        day.checked_add_months(months)
    };
    moved.unwrap_or(day)
}

fn letter(key: &KeyEvent) -> Option<char> {
    match key.code {
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(c.to_ascii_lowercase())
        }
        _ => None,
    }
}

impl State {
    /// The view on `today`, weeks from Monday, and the first work to do.
    #[cfg(test)]
    pub fn new(tz: Tz, today: NaiveDate) -> (Self, Vec<Effect>) {
        Self::with_week_start(tz, today, Weekday::Mon)
    }

    pub fn with_week_start(tz: Tz, today: NaiveDate, week_start: Weekday) -> (Self, Vec<Effect>) {
        let mut state = Self {
            tz,
            today,
            view: View::Month,
            day: today,
            agenda_start: today,
            selected: 0,
            calendars: Vec::new(),
            accounts: Vec::new(),
            default_calendar: None,
            visibility: Visibility::default(),
            groups: Vec::new(),
            events: Vec::new(),
            all_events: Vec::new(),
            loaded: None,
            requested: None,
            generation: 0,
            overlay: Overlay::None,
            search: None,
            syncing: HashSet::new(),
            attention: 0,
            message: None,
            theme: Theme::fallback(theme::Depth::True),
            themes: Vec::new(),
            config_dir: None,
            week_start,
            day_hours: DayHours::default(),
            show_pane: true,
            follow: None,
        };
        let mut effects = vec![Effect::Calendars, Effect::Statuses];
        effects.extend(state.ensure_loaded());
        (state, effects)
    }

    /// Days shown by the current view, `start..end`.
    pub fn range(&self) -> (NaiveDate, NaiveDate) {
        match self.view {
            View::Month => {
                let weeks = layout::month_weeks(self.day, self.week_start);
                let start = weeks[0];
                (start, start + Duration::days(7 * weeks.len() as i64))
            }
            View::Week => {
                let start = layout::week_start_of(self.day, self.week_start);
                (start, start + Duration::days(7))
            }
            View::Day => (self.day, self.day + Duration::days(1)),
            View::Agenda => (
                self.agenda_start,
                self.agenda_start + Duration::days(AGENDA_DAYS),
            ),
        }
    }

    /// Loads the visible days, plus as many again on each side so that the
    /// next step back or forward is usually instant. Nothing if they are
    /// loaded or on their way.
    fn ensure_loaded(&mut self) -> Option<Effect> {
        let (start, end) = self.range();
        let covers =
            |r: Option<(NaiveDate, NaiveDate)>| r.is_some_and(|(s, e)| s <= start && end <= e);
        if covers(self.loaded) || covers(self.requested) {
            return None;
        }
        let pad = (end - start).max(Duration::days(7));
        let (start, end) = (start - pad, end + pad);
        self.generation += 1;
        self.requested = Some((start, end));
        Some(Effect::Load {
            generation: self.generation,
            start,
            end,
        })
    }

    /// Loads again, e.g. after a change.
    fn reload(&mut self) -> Option<Effect> {
        self.loaded = None;
        self.requested = None;
        self.ensure_loaded()
    }

    /// Calendars that can take new events.
    pub fn writable(&self) -> Vec<&Calendar> {
        self.calendars.iter().filter(|c| !c.read_only).collect()
    }

    pub fn calendar(&self, id: &str) -> Option<&Calendar> {
        self.calendars.iter().find(|c| c.id == id)
    }

    /// Whether the calendar's events are shown (unknown calendars are).
    pub fn is_shown(&self, calendar_id: &str) -> bool {
        self.calendar(calendar_id)
            .is_none_or(|c| self.visibility.shown(c))
    }

    pub fn hidden_count(&self) -> usize {
        self.calendars
            .iter()
            .filter(|c| !self.visibility.shown(c))
            .count()
    }

    /// The events of shown calendars, after a load or a change of choices.
    fn refilter(&mut self) {
        let shown: Vec<Occurrence> = self
            .all_events
            .iter()
            .filter(|o| self.is_shown(&o.calendar_id))
            .cloned()
            .collect();
        self.events = shown;
    }

    /// The picker's rows: every calendar, the groups, then the calendars
    /// account by account.
    pub fn picker_rows(&self) -> Vec<PickerRow> {
        let mut rows = vec![PickerRow::All];
        rows.extend((0..self.groups.len()).map(PickerRow::Group));
        let account_order = |c: &Calendar| {
            self.accounts
                .iter()
                .position(|a| a.id == c.account_id)
                .unwrap_or(usize::MAX)
        };
        let mut calendars: Vec<usize> = (0..self.calendars.len()).collect();
        calendars.sort_by_key(|&i| account_order(&self.calendars[i]));
        rows.extend(calendars.into_iter().map(PickerRow::Calendar));
        rows
    }

    pub fn selection(&self) -> Selection {
        visibility::selection(&self.groups, &self.calendars, &self.visibility)
    }

    pub fn account_name(&self, id: &str) -> &str {
        self.accounts
            .iter()
            .find(|a| a.id == id)
            .map_or("", |a| a.name.as_str())
    }

    /// The occurrences on `day` with their labels, in display order.
    pub fn on_day(&self, day: NaiveDate) -> Vec<(&Occurrence, String)> {
        show::on_day(&self.events, day, &self.tz)
    }

    /// The agenda's or the search results' rows: (day, occurrence, label).
    pub fn list(&self) -> Vec<(NaiveDate, &Occurrence, String)> {
        if let Some(search) = &self.search {
            let results = search.results.as_deref().unwrap_or_default();
            return results
                .iter()
                .filter(|o| self.is_shown(&o.calendar_id))
                .filter_map(|o| {
                    let day = crate::start_day(&o.timing, &self.tz);
                    Some((day, o, show::day_label(o, day, &self.tz)?))
                })
                .collect();
        }
        (0..AGENDA_DAYS)
            .map(|n| self.agenda_start + Duration::days(n))
            .flat_map(|day| {
                self.on_day(day)
                    .into_iter()
                    .map(move |(o, label)| (day, o, label))
            })
            .collect()
    }

    /// The highlighted event, if the view has one.
    pub fn selected_event(&self) -> Option<&Occurrence> {
        if self.search.is_some() || self.view == View::Agenda {
            let selected = self.search.as_ref().map_or(self.selected, |s| s.selected);
            return self.list().get(selected).map(|(_, o, _)| *o);
        }
        match self.view {
            View::Week | View::Day => self.on_day(self.day).get(self.selected).map(|(o, _)| *o),
            _ => None,
        }
    }

    pub fn update(&mut self, msg: Msg) -> Vec<Effect> {
        match msg {
            Msg::Key(key) => {
                self.message = None;
                self.key(key)
            }
            Msg::Loaded {
                generation,
                range,
                result,
            } => {
                if generation != self.generation {
                    return Vec::new(); // an older request
                }
                self.requested = None;
                match result {
                    Ok(events) => {
                        self.all_events = events;
                        self.refilter();
                        self.loaded = Some(range);
                        if let Some(id) = self.follow.take() {
                            self.select_saved(&id);
                        }
                    }
                    Err(e) => self.message = Some(format!("Could not load events: {e}")),
                }
                Vec::new()
            }
            Msg::Calendars(list) => {
                let CalendarList {
                    calendars,
                    accounts,
                    default,
                    visibility,
                    groups,
                    day_hours,
                } = *list;
                self.day_hours = day_hours;
                self.calendars = calendars;
                self.accounts = accounts;
                self.default_calendar = default;
                self.visibility = visibility;
                self.groups = groups;
                self.refilter();
                let last = self.picker_rows().len() - 1;
                if let Overlay::Calendars(selected) = &mut self.overlay {
                    *selected = (*selected).min(last);
                }
                Vec::new()
            }
            Msg::DayHoursSaved(result) => {
                if let Err(e) = result {
                    self.message = Some(format!("Could not save the hours shown: {e}"));
                }
                Vec::new()
            }
            Msg::ThemeSaved(result) => {
                self.message = Some(match result {
                    Ok(()) => format!("Theme: {}.", self.theme.name),
                    Err(e) => format!("Could not save the theme: {e}"),
                });
                Vec::new()
            }
            Msg::VisibilitySaved(result) => {
                if let Err(e) = result {
                    self.message = Some(format!("Could not save which calendars are shown: {e}"));
                }
                Vec::new()
            }
            Msg::Statuses(statuses) => {
                self.attention = statuses.iter().filter(|s| show::needs_attention(s)).count();
                Vec::new()
            }
            Msg::Created(result) => self.created(result),
            Msg::Updated(result) => self.updated(result),
            Msg::Deleted { title, result } => match result {
                Ok(remote) => {
                    let mut effects = Vec::new();
                    let mut message = format!("Deleted “{title}”.");
                    if remote {
                        message += " The server is updated shortly.";
                        effects.push(Effect::Changed);
                    }
                    self.message = Some(message);
                    effects.extend(self.after_change());
                    effects
                }
                Err(e) => {
                    self.message = Some(format!("Could not delete “{title}”: {e}"));
                    Vec::new()
                }
            },
            Msg::Found { generation, result } => {
                if let Some(search) = self.search.as_mut().filter(|s| s.generation == generation) {
                    match result {
                        Ok(found) => search.results = Some(found),
                        Err(e) => {
                            search.results = Some(Vec::new());
                            self.message = Some(format!("Search failed: {e}"));
                        }
                    }
                }
                Vec::new()
            }
            Msg::Sync(event) => self.sync_event(event),
            Msg::Resized => Vec::new(),
        }
    }

    fn sync_event(&mut self, event: SyncEvent) -> Vec<Effect> {
        match event {
            SyncEvent::Syncing { account_id } => {
                self.syncing.insert(account_id);
                Vec::new()
            }
            SyncEvent::Synced {
                account_id,
                changed,
            } => {
                self.syncing.remove(&account_id);
                let mut effects = vec![Effect::Statuses];
                if changed {
                    effects.push(Effect::Calendars);
                    effects.extend(self.reload());
                }
                effects
            }
            SyncEvent::Failed { account_id, .. } => {
                self.syncing.remove(&account_id);
                vec![Effect::Statuses]
            }
        }
    }

    fn created(&mut self, result: Result<Box<CalendarEvent>, String>) -> Vec<Effect> {
        let Overlay::Form(form) = &mut self.overlay else {
            return Vec::new();
        };
        match result {
            Err(e) => {
                form.saving = false;
                form.error = Some(e);
                Vec::new()
            }
            Ok(event) => {
                self.overlay = Overlay::None;
                self.day = crate::start_day(&event.timing, &self.tz);
                self.agenda_start = self.day;
                let calendar = self
                    .calendar(&event.calendar_id)
                    .map_or("", |c| c.name.as_str());
                let mut message = format!("Added “{}” to {calendar}.", event.title);
                if !self.is_shown(&event.calendar_id) {
                    message += " That calendar is hidden: press c to show it.";
                }
                let mut effects = Vec::new();
                if event.sync_status == SyncStatus::PendingSync {
                    message += " It uploads shortly.";
                    effects.push(Effect::Changed);
                }
                self.message = Some(message);
                self.selected = 0;
                self.follow = Some(event.id.clone());
                effects.extend(self.reload());
                effects
            }
        }
    }

    fn updated(&mut self, result: Result<Box<Occurrence>, String>) -> Vec<Effect> {
        let Overlay::Form(form) = &mut self.overlay else {
            return Vec::new();
        };
        match result {
            Err(e) => {
                form.saving = false;
                form.error = Some(e);
                Vec::new()
            }
            Ok(occurrence) => {
                self.overlay = Overlay::None;
                if self.search.is_none() {
                    self.go_to(crate::start_day(&occurrence.timing, &self.tz));
                }
                let mut message = format!("Saved “{}”.", occurrence.title);
                let mut effects = Vec::new();
                if occurrence.sync_status == SyncStatus::PendingSync {
                    message += " It uploads shortly.";
                    effects.push(Effect::Changed);
                }
                self.message = Some(message);
                self.follow = Some(occurrence.id.clone());
                effects.extend(self.after_change());
                effects
            }
        }
    }

    /// Selects the saved event `id` (or an occurrence of the series `id`)
    /// on the selected day.
    fn select_saved(&mut self, id: &str) {
        let is = |o: &Occurrence| o.id == id || o.series_id.as_deref() == Some(id);
        let found = match self.view {
            View::Week | View::Day => self.on_day(self.day).iter().position(|(o, _)| is(o)),
            View::Agenda => self
                .list()
                .iter()
                .position(|(d, o, _)| *d == self.day && is(o)),
            View::Month => None,
        };
        if let Some(found) = found {
            self.selected = found;
        }
    }

    /// After an edit or deletion: the view, and any search results, are
    /// read again.
    fn after_change(&mut self) -> Vec<Effect> {
        let mut effects: Vec<Effect> = self.reload().into_iter().collect();
        if let Some(search) = self.search.as_mut().filter(|s| s.results.is_some()) {
            self.generation += 1;
            search.generation = self.generation;
            effects.push(Effect::Search {
                generation: search.generation,
                text: search.query.trim().to_owned(),
            });
        }
        effects
    }

    /// The event can be changed: its calendar isn't read-only.
    fn changeable(&mut self, event: &Occurrence) -> bool {
        match self.calendar(&event.calendar_id) {
            Some(c) if c.read_only => {
                self.message = Some(format!("“{}” is read-only.", c.name));
                false
            }
            _ => true,
        }
    }

    /// Opens the form filled in with `event`.
    fn edit(&mut self, event: &Occurrence) {
        if !self.changeable(event) {
            return;
        }
        let (date, time, length) = match event.timing {
            calendar_core::EventTiming::AllDay {
                start_date,
                end_date,
            } => (
                start_date,
                String::new(),
                calendar_core::input::format_length(end_date - start_date),
            ),
            _ => {
                let bounds = event.timing.bounds(&self.tz);
                let start = bounds.start.with_timezone(&self.tz).naive_local();
                (
                    start.date(),
                    start.format("%H:%M").to_string(),
                    calendar_core::input::format_length(bounds.end - bounds.start),
                )
            }
        };
        let when = [date.format("%Y-%m-%d").to_string(), time, length];
        let calendar = self
            .writable()
            .iter()
            .position(|c| c.id == event.calendar_id)
            .unwrap_or(0);
        let mut form = Form {
            calendar,
            ..Form::default()
        };
        form.values[TITLE].clone_from(&event.title);
        form.values[LOCATION].clone_from(&event.location);
        form.values[DATE..=LENGTH].clone_from_slice(&when);
        form.editing = Some((Box::new(event.clone()), when));
        self.overlay = Overlay::Form(Box::new(form));
    }

    /// Asks before deleting `event`, and for a repeating one, which
    /// occurrences.
    fn delete(&mut self, event: &Occurrence) {
        if self.changeable(event) {
            self.overlay = Overlay::Choose(Choice {
                event: Box::new(event.clone()),
                action: Action::Delete,
            });
        }
    }

    fn choose_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let Overlay::Choose(choice) = &self.overlay else {
            return Vec::new();
        };
        let repeating = choice.event.series_id.is_some();
        // A repeating event moves to another calendar as a whole.
        let part = !choice.moves();
        let scope = match (letter(&key), repeating) {
            (Some('o'), true) if part => Some(Scope::Occurrence),
            (Some('f'), true) if part => Some(Scope::Following),
            (Some('a'), true) => Some(Scope::Series),
            (Some('y'), false) => Some(Scope::Event),
            _ if key.code == KeyCode::Enter && !repeating => Some(Scope::Event),
            _ => None,
        };
        let cancel = key.code == KeyCode::Esc || letter(&key) == Some('n');
        if scope.is_none() && !cancel {
            return Vec::new();
        }
        let Overlay::Choose(Choice { event, action }) =
            std::mem::replace(&mut self.overlay, Overlay::None)
        else {
            return Vec::new();
        };
        match (action, scope) {
            (Action::Save(saved), None) => self.overlay = Overlay::Form(saved.1),
            (Action::Delete, None) => {}
            (Action::Save(saved), Some(scope)) => {
                let (draft, mut form) = *saved;
                form.saving = true;
                self.overlay = Overlay::Form(form);
                return vec![Effect::Update {
                    id: event.id.clone(),
                    draft,
                    scope,
                }];
            }
            (Action::Delete, Some(scope)) => {
                self.message = Some("Deleting…".to_owned());
                return vec![Effect::Delete {
                    id: event.id.clone(),
                    scope,
                    title: event.title.clone(),
                }];
            }
        }
        Vec::new()
    }

    fn key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            return vec![Effect::Quit];
        }
        match &mut self.overlay {
            Overlay::Form(_) => return self.form_key(key),
            Overlay::Choose(_) => return self.choose_key(key),
            Overlay::Details(event) => {
                let event = event.clone();
                match (key.code, letter(&key)) {
                    (_, Some('e')) => self.edit(&event),
                    (KeyCode::Delete, _) | (_, Some('x')) => self.delete(&event),
                    (KeyCode::Esc | KeyCode::Enter, _) | (_, Some('q')) => {
                        self.overlay = Overlay::None;
                    }
                    _ => {}
                }
                return Vec::new();
            }
            Overlay::Palette { .. } => return self.palette_key(key),
            Overlay::Calendars(_) => return self.picker_key(key),
            Overlay::Themes { .. } => return self.themes_key(key),
            Overlay::None => {}
        }
        if self.search.as_ref().is_some_and(|s| s.editing) {
            return self.search_key(key);
        }
        if ctrl && key.code == KeyCode::Char('k') {
            self.open_palette();
            return Vec::new();
        }
        if (ctrl && key.code == KeyCode::Char('f')) || key.code == KeyCode::Char('/') {
            let query = self.search.take().map(|s| s.query).unwrap_or_default();
            self.search = Some(Search {
                query,
                editing: true,
                ..Search::default()
            });
            return Vec::new();
        }
        let in_list = self.search.is_some() || self.view == View::Agenda;
        if key.code == KeyCode::Char('T') {
            self.open_themes();
            return Vec::new();
        }
        // H, as in the desktop app (h alone is the previous day).
        if key.code == KeyCode::Char('H') {
            return self.toggle_hours();
        }
        match (key.code, letter(&key)) {
            (KeyCode::Esc, _) | (_, Some('q')) => {
                if self.search.take().is_some() {
                    Vec::new()
                } else {
                    vec![Effect::Quit]
                }
            }
            (_, Some('?' | ':')) => {
                self.open_palette();
                Vec::new()
            }
            (_, Some('c')) => {
                self.overlay = Overlay::Calendars(0);
                Vec::new()
            }
            (_, Some('i')) => {
                self.show_pane = !self.show_pane;
                Vec::new()
            }
            (_, Some('t')) => {
                self.search = None;
                self.go_to(self.today)
            }
            (_, Some(c @ ('m' | 'w' | 'd' | 'a'))) => {
                self.search = None;
                self.view = match c {
                    'm' => View::Month,
                    'w' => View::Week,
                    'd' => View::Day,
                    _ => View::Agenda,
                };
                if self.view == View::Agenda {
                    // The agenda starts at the selected day.
                    self.agenda_start = self.day;
                }
                self.go_to(self.day)
            }
            (KeyCode::Left, _) | (_, Some('h')) if !in_list => {
                self.go_to(self.day - Duration::days(1))
            }
            (KeyCode::Right, _) | (_, Some('l')) if !in_list => {
                self.go_to(self.day + Duration::days(1))
            }
            (KeyCode::Up, _) | (_, Some('k')) => self.step(-1),
            (KeyCode::Down, _) | (_, Some('j')) => self.step(1),
            (KeyCode::PageUp, _) | (_, Some('[')) => self.period(-1),
            (KeyCode::PageDown, _) | (_, Some(']')) => self.period(1),
            (KeyCode::Enter, _) => {
                if self.view == View::Month && self.search.is_none() {
                    self.view = View::Day;
                    return self.go_to(self.day);
                }
                if let Some(event) = self.selected_event() {
                    self.overlay = Overlay::Details(Box::new(event.clone()));
                }
                Vec::new()
            }
            (_, Some('n')) => {
                self.open_form();
                Vec::new()
            }
            (_, Some('e')) => {
                if let Some(event) = self.selected_event().cloned() {
                    self.edit(&event);
                }
                Vec::new()
            }
            (KeyCode::Delete, _) | (_, Some('x')) => {
                if let Some(event) = self.selected_event().cloned() {
                    self.delete(&event);
                }
                Vec::new()
            }
            (_, Some('s')) => {
                self.message = Some("Syncing…".to_owned());
                vec![Effect::SyncNow]
            }
            (_, Some('r')) => {
                let mut effects = vec![Effect::Calendars, Effect::Statuses];
                effects.extend(self.reload());
                effects
            }
            _ => Vec::new(),
        }
    }

    fn picker_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let rows = self.picker_rows();
        let Overlay::Calendars(selected) = &mut self.overlay else {
            return Vec::new();
        };
        match (key.code, letter(&key)) {
            (KeyCode::Esc, _) | (_, Some('q' | 'c')) => self.overlay = Overlay::None,
            (KeyCode::Up, _) | (_, Some('k')) => *selected = selected.saturating_sub(1),
            (KeyCode::Down, _) | (_, Some('j')) => *selected = (*selected + 1).min(rows.len() - 1),
            (KeyCode::Home, _) => *selected = 0,
            (KeyCode::End, _) => *selected = rows.len() - 1,
            (KeyCode::Enter, _) | (_, Some(' ')) => {
                let row = rows[*selected];
                return self.apply_row(row);
            }
            _ => {}
        }
        Vec::new()
    }

    /// Shows every calendar, a group's, or shows or hides one calendar.
    fn apply_row(&mut self, row: PickerRow) -> Vec<Effect> {
        let changes = match row {
            PickerRow::All => visibility::exactly(&self.calendars, None),
            PickerRow::Group(i) => {
                visibility::exactly(&self.calendars, Some(&self.groups[i].calendar_ids))
            }
            PickerRow::Calendar(i) => {
                let c = &self.calendars[i];
                HashMap::from([(c.id.clone(), !self.visibility.shown(c))])
            }
        };
        self.visibility.set(&changes);
        self.refilter();
        self.selected = 0;
        if let Some(search) = &mut self.search {
            search.selected = 0;
        }
        vec![Effect::SaveVisibility(changes)]
    }

    /// Uses theme `index` of [`State::themes`] and saves the choice.
    fn use_theme(&mut self, index: usize) -> Vec<Effect> {
        let Some(entry) = self.themes.get(index) else {
            return Vec::new();
        };
        self.overlay = Overlay::None;
        match &entry.theme {
            Ok(theme) => {
                self.theme = theme.clone();
                match &self.config_dir {
                    Some(dir) => vec![Effect::SaveTheme {
                        dir: dir.clone(),
                        id: entry.id.clone(),
                    }],
                    None => {
                        self.message = Some(
                            "Theme changed until ucal closes: no config directory (set HOME)."
                                .to_owned(),
                        );
                        Vec::new()
                    }
                }
            }
            Err(e) => {
                self.message = Some(e.clone());
                Vec::new()
            }
        }
    }

    fn open_palette(&mut self) {
        self.overlay = Overlay::Palette {
            query: String::new(),
            selected: 0,
        };
    }

    /// Everything that can be done now, with the key that does the same.
    pub fn commands(&self) -> Vec<Command> {
        use commands::key;
        let plain = |code| Run::Key(code, KeyModifiers::NONE);
        let in_list = self.search.is_some() || self.view == View::Agenda;
        let period = match self.view {
            View::Month => "month",
            View::Week => "week",
            View::Day => "day",
            View::Agenda => "page",
        };
        let mut list = vec![
            Command::new("View", "Today", "t", key('t')),
            Command::new("View", "Month view", "m", key('m')),
            Command::new("View", "Week view", "w", key('w')),
            Command::new("View", "Day view", "d", key('d')),
            Command::new("View", "Agenda", "a", key('a')).keywords("list upcoming"),
            Command::new("View", format!("Next {period}"), "]", key(']')),
            Command::new("View", format!("Previous {period}"), "[", key('[')),
        ];
        if !in_list {
            list.push(Command::new("View", "Next day", "→", plain(KeyCode::Right)));
            list.push(Command::new(
                "View",
                "Previous day",
                "←",
                plain(KeyCode::Left),
            ));
        }
        if matches!(self.view, View::Day | View::Week) && self.search.is_none() {
            let title = match self.day_hours {
                DayHours::Work => "Show the whole day",
                DayHours::Full => "Show working hours only",
            };
            list.push(Command::new("View", title, "H", key('H')).keywords("hours timeline work"));
        }
        if self.view != View::Month || self.search.is_some() {
            let title = if self.show_pane {
                "Hide the details pane"
            } else {
                "Show the details pane"
            };
            list.push(Command::new("View", title, "i", key('i')).keywords("preview"));
        }
        list.push(Command::new("Event", "New event", "n", key('n')).keywords("add create"));
        if self.selected_event().is_some() {
            list.push(
                Command::new(
                    "Event",
                    "Open the selected event",
                    "Enter",
                    plain(KeyCode::Enter),
                )
                .keywords("details"),
            );
            list.push(
                Command::new("Event", "Change the selected event", "e", key('e')).keywords("edit"),
            );
            list.push(
                Command::new("Event", "Delete the selected event", "x", key('x'))
                    .keywords("remove"),
            );
        }
        list.extend([
            Command::new("Find", "Search", "/", key('/')).keywords("find"),
            Command::new("Sync", "Sync now", "s", key('s')).keywords("synchronize"),
            Command::new("Sync", "Read again from the database", "r", key('r'))
                .keywords("reload refresh"),
            Command::new("Calendars", "Choose the calendars shown", "c", key('c'))
                .keywords("hide show visibility"),
            Command::new(
                "Calendars",
                "All calendars",
                "",
                Run::Calendars(PickerRow::All),
            )
            .keywords("show every"),
        ]);
        for (i, group) in self.groups.iter().enumerate() {
            list.push(Command::new(
                "Calendars",
                format!("Group: {}", group.name),
                "",
                Run::Calendars(PickerRow::Group(i)),
            ));
        }
        for (i, calendar) in self.calendars.iter().enumerate() {
            let verb = if self.visibility.shown(calendar) {
                "Hide"
            } else {
                "Show"
            };
            list.push(Command::new(
                "Calendars",
                format!("{verb} {}", calendar.name),
                "",
                Run::Calendars(PickerRow::Calendar(i)),
            ));
        }
        list.push(
            Command::new("Theme", "Choose the theme", "T", key('T')).keywords("colours colors"),
        );
        for (i, entry) in self.themes.iter().enumerate() {
            if let Ok(theme) = &entry.theme
                && theme.id != self.theme.id
            {
                list.push(
                    Command::new("Theme", format!("Theme: {}", theme.name), "", Run::Theme(i))
                        .keywords("colours colors"),
                );
            }
        }
        list.push(Command::new("App", "Quit", "q", key('q')).keywords("exit close"));
        list
    }

    /// The palette's rows for `query`: a day first when the query names
    /// one ("fri", "2026-12-24"), then the matching commands.
    pub fn palette_items(&self, query: &str) -> Vec<Command> {
        let mut items = Vec::new();
        if let Ok(day) = parse_date(query, self.today) {
            items.push(Command::new(
                "Go to",
                format!("Go to {}", day.format("%a %-d %b %Y")),
                "",
                Run::GoTo(day),
            ));
        }
        let all = self.commands();
        items.extend(commands::filter(&all, query).into_iter().cloned());
        items
    }

    fn palette_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let Overlay::Palette { query, selected } = &mut self.overlay else {
            return Vec::new();
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => self.overlay = Overlay::None,
            KeyCode::Up => *selected = selected.saturating_sub(1),
            KeyCode::Down => *selected += 1,
            KeyCode::Char('p') if ctrl => *selected = selected.saturating_sub(1),
            KeyCode::Char('n') if ctrl => *selected += 1,
            KeyCode::Backspace => {
                query.pop();
                *selected = 0;
            }
            KeyCode::Char(c) if !ctrl => {
                query.push(c);
                *selected = 0;
            }
            KeyCode::Enter => {
                let (query, selected) = (query.clone(), *selected);
                let items = self.palette_items(&query);
                self.overlay = Overlay::None;
                return match items.into_iter().nth(selected) {
                    Some(command) => self.run(command.run),
                    None => Vec::new(),
                };
            }
            _ => {}
        }
        // Stay on a row that exists.
        if let Overlay::Palette { query, selected } = &self.overlay {
            let count = self.palette_items(query).len();
            let last = count.saturating_sub(1);
            if *selected > last {
                let query = query.clone();
                self.overlay = Overlay::Palette {
                    query,
                    selected: last,
                };
            }
        }
        Vec::new()
    }

    fn run(&mut self, run: Run) -> Vec<Effect> {
        match run {
            Run::Key(code, modifiers) => self.key(KeyEvent::new(code, modifiers)),
            Run::Theme(index) => self.use_theme(index),
            Run::Calendars(row) => self.apply_row(row),
            Run::GoTo(day) => {
                self.search = None;
                if self.view == View::Agenda {
                    self.agenda_start = day;
                }
                self.go_to(day)
            }
        }
    }

    /// Working hours (08:00–18:00) or the whole day, in the day and week.
    fn toggle_hours(&mut self) -> Vec<Effect> {
        if !matches!(self.view, View::Day | View::Week) || self.search.is_some() {
            self.message = Some("H changes the hours of the day and week views.".to_owned());
            return Vec::new();
        }
        self.day_hours = match self.day_hours {
            DayHours::Work => DayHours::Full,
            DayHours::Full => DayHours::Work,
        };
        self.message = Some(
            match self.day_hours {
                DayHours::Work => "Working hours, 08:00–18:00 (H: the whole day).",
                DayHours::Full => "The whole day (H: working hours).",
            }
            .to_owned(),
        );
        vec![Effect::SaveDayHours(self.day_hours)]
    }

    fn open_themes(&mut self) {
        if self.themes.is_empty() {
            self.message = Some("No themes to choose from.".to_owned());
            return;
        }
        let selected = self
            .themes
            .iter()
            .position(|e| e.id == self.theme.id)
            .unwrap_or(0);
        self.overlay = Overlay::Themes {
            selected,
            previous: Box::new(self.theme.clone()),
        };
    }

    /// Up and down preview each theme; Enter keeps it, Esc goes back.
    fn themes_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let count = self.themes.len();
        let Overlay::Themes { selected, previous } = &mut self.overlay else {
            return Vec::new();
        };
        let moved = match (key.code, letter(&key)) {
            (KeyCode::Esc, _) | (_, Some('q')) => {
                self.theme = (**previous).clone();
                self.overlay = Overlay::None;
                return Vec::new();
            }
            (KeyCode::Up, _) | (_, Some('k')) => selected.saturating_sub(1),
            (KeyCode::Down, _) | (_, Some('j')) => (*selected + 1).min(count - 1),
            (KeyCode::Enter, _) => {
                let index = *selected;
                return self.use_theme(index);
            }
            _ => return Vec::new(),
        };
        *selected = moved;
        match &self.themes[moved].theme {
            Ok(theme) => {
                self.theme = theme.clone();
                self.message = None;
            }
            Err(e) => self.message = Some(e.clone()),
        }
        Vec::new()
    }

    /// Selects `day` in the current view and loads what it shows.
    fn go_to(&mut self, day: NaiveDate) -> Vec<Effect> {
        self.day = day;
        let (start, end) = (
            self.agenda_start,
            self.agenda_start + Duration::days(AGENDA_DAYS),
        );
        if self.view != View::Agenda || day < start || day >= end {
            self.agenda_start = day;
        }
        self.selected = 0;
        if self.view == View::Agenda {
            // The first event on or after the day.
            self.selected = self
                .list()
                .iter()
                .position(|(d, _, _)| *d >= day)
                .unwrap_or(0);
        }
        self.ensure_loaded().into_iter().collect()
    }

    /// Up and down: a week in the month view, else the previous or next event.
    fn step(&mut self, n: i64) -> Vec<Effect> {
        if let Some(search) = &mut self.search {
            let count = search.results.as_ref().map_or(0, Vec::len);
            search.selected = search
                .selected
                .saturating_add_signed(n as isize)
                .min(count.saturating_sub(1));
            return Vec::new();
        }
        match self.view {
            View::Month => self.go_to(self.day + Duration::days(7 * n)),
            View::Agenda => {
                let days: Vec<NaiveDate> = self.list().iter().map(|(d, _, _)| *d).collect();
                if days.is_empty() {
                    return Vec::new();
                }
                self.selected = self
                    .selected
                    .saturating_add_signed(n as isize)
                    .min(days.len() - 1);
                self.day = days[self.selected];
                Vec::new()
            }
            View::Week | View::Day => {
                let count = self.on_day(self.day).len();
                self.selected = self
                    .selected
                    .saturating_add_signed(n as isize)
                    .min(count.saturating_sub(1));
                Vec::new()
            }
        }
    }

    /// Page up and down: the previous or next month, week, day or agenda page.
    fn period(&mut self, n: i32) -> Vec<Effect> {
        self.search = None;
        match self.view {
            View::Month => self.go_to(add_months(self.day, n)),
            View::Week => self.go_to(self.day + Duration::days(7 * i64::from(n))),
            View::Day => self.go_to(self.day + Duration::days(i64::from(n))),
            View::Agenda => {
                self.agenda_start += Duration::days(AGENDA_DAYS * i64::from(n));
                self.day = self.agenda_start;
                self.selected = 0;
                self.ensure_loaded().into_iter().collect()
            }
        }
    }

    fn open_form(&mut self) {
        let writable = self.writable();
        if writable.is_empty() {
            self.message = Some("No calendar can take new events.".to_owned());
            return;
        }
        let calendar = self
            .default_calendar
            .as_deref()
            .and_then(|id| writable.iter().position(|c| c.id == id))
            .unwrap_or(0);
        let mut form = Form {
            calendar,
            ..Form::default()
        };
        form.values[DATE] = self.day.format("%Y-%m-%d").to_string();
        self.overlay = Overlay::Form(Box::new(form));
    }

    fn form_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let calendars = self.writable().len();
        let draft = self.form_draft();
        let Overlay::Form(form) = &mut self.overlay else {
            return Vec::new();
        };
        if form.saving {
            return Vec::new();
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let today = self.today;
        // Date, time and length step with the arrows (typing still works).
        let stepped = match (form.focus, key.code) {
            (DATE, KeyCode::Left) => step_date(form, today, -1, 0),
            (DATE, KeyCode::Right) => step_date(form, today, 1, 0),
            (DATE, KeyCode::Up) => step_date(form, today, -7, 0),
            (DATE, KeyCode::Down) => step_date(form, today, 7, 0),
            (DATE, KeyCode::PageUp) => step_date(form, today, 0, -1),
            (DATE, KeyCode::PageDown) => step_date(form, today, 0, 1),
            (DATE, KeyCode::Home) => {
                form.values[DATE] = today.format("%Y-%m-%d").to_string();
                true
            }
            (TIME, KeyCode::Up) => step_time(form, if shift { 60 } else { 15 }),
            (TIME, KeyCode::Down) => step_time(form, if shift { -60 } else { -15 }),
            // Konsole keeps Shift+↑↓ for scrolling: PgUp/PgDn move an hour.
            (TIME, KeyCode::PageUp) => step_time(form, 60),
            (TIME, KeyCode::PageDown) => step_time(form, -60),
            (LENGTH, KeyCode::Up) => step_length(form, 1),
            (LENGTH, KeyCode::Down) => step_length(form, -1),
            _ => false,
        };
        if stepped {
            form.error = None;
            return Vec::new();
        }
        // On the date, time and length, Enter keeps what was chosen and
        // moves on: choosing one mustn't save a half-filled event.
        // Elsewhere Enter saves, so "title, Enter" still adds an event.
        if key.code == KeyCode::Enter && matches!(form.focus, DATE | TIME | LENGTH) {
            form.error = None;
            form.focus += 1;
            return Vec::new();
        }
        match key.code {
            KeyCode::Esc => self.overlay = Overlay::None,
            KeyCode::Tab | KeyCode::Down => form.focus = (form.focus + 1) % FIELDS.len(),
            KeyCode::BackTab | KeyCode::Up => {
                form.focus = (form.focus + FIELDS.len() - 1) % FIELDS.len();
            }
            KeyCode::Left | KeyCode::Right if form.focus == CALENDAR && calendars > 0 => {
                let step = if key.code == KeyCode::Left {
                    calendars - 1
                } else {
                    1
                };
                form.calendar = (form.calendar + step) % calendars;
            }
            KeyCode::Enter => match draft {
                Ok(draft) => {
                    form.error = None;
                    let Some((event, _)) = &form.editing else {
                        form.saving = true;
                        return vec![Effect::Create(draft)];
                    };
                    if event.series_id.is_none() {
                        form.saving = true;
                        return vec![Effect::Update {
                            id: event.id.clone(),
                            draft,
                            scope: Scope::Event,
                        }];
                    }
                    // A repeating event: ask which occurrences.
                    let event = event.clone();
                    let Overlay::Form(form) = std::mem::replace(&mut self.overlay, Overlay::None)
                    else {
                        return Vec::new();
                    };
                    self.overlay = Overlay::Choose(Choice {
                        event,
                        action: Action::Save(Box::new((draft, form))),
                    });
                }
                Err(e) => form.error = Some(e),
            },
            KeyCode::Backspace if form.focus != CALENDAR => {
                form.values[form.focus].pop();
            }
            KeyCode::Char(c) if form.focus != CALENDAR && !ctrl => form.values[form.focus].push(c),
            _ => {}
        }
        Vec::new()
    }

    /// When the form's event is: its date, time and length as typed (an
    /// untouched date, time and length keep the event's own timing,
    /// including its time zone or floating time), or what is wrong.
    pub fn form_timing(&self, form: &Form) -> Result<calendar_core::EventTiming, String> {
        let text = |i: usize| form.values[i].trim();
        let optional = |i: usize| Some(text(i)).filter(|t| !t.is_empty());
        let editing = form.editing.as_ref();
        let unchanged = editing.is_some_and(|(_, when)| {
            when.iter()
                .zip(&form.values[DATE..=LENGTH])
                .all(|(before, now)| before.trim() == now.trim())
        });
        if let (true, Some((event, _))) = (unchanged, editing) {
            Ok(event.timing.clone())
        } else {
            crate::timing(
                self.tz,
                self.today,
                text(DATE),
                optional(TIME),
                optional(LENGTH),
            )
            .map_err(|e| {
                let e = e.to_string();
                // Messages start in lower case for the "ucal: …" prefix.
                let mut chars = e.chars();
                chars
                    .next()
                    .map_or(e.clone(), |c| c.to_uppercase().chain(chars).collect())
                    + "."
            })
        }
    }

    /// The event the form describes, or what is wrong with it.
    fn form_draft(&self) -> Result<EventDraft, String> {
        let Overlay::Form(form) = &self.overlay else {
            return Err("no form".to_owned());
        };
        let text = |i: usize| form.values[i].trim();
        if text(TITLE).is_empty() {
            return Err("Give the event a title.".to_owned());
        }
        let editing = form.editing.as_ref();
        let timing = self.form_timing(form)?;
        let calendar = self
            .writable()
            .get(form.calendar)
            .map(|c| c.id.clone())
            .ok_or("No calendar can take new events.")?;
        // The form doesn't show these: an edit keeps them as they are.
        let (description, rrule) = editing.map_or((String::new(), None), |(event, _)| {
            (event.description.clone(), event.rrule.clone())
        });
        Ok(EventDraft {
            calendar_id: calendar,
            title: text(TITLE).to_owned(),
            description,
            location: text(LOCATION).to_owned(),
            timing,
            rrule,
            reminders: None,
        })
    }

    fn search_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let Some(search) = &mut self.search else {
            return Vec::new();
        };
        match key.code {
            KeyCode::Esc => {
                if search.results.is_some() {
                    search.editing = false;
                } else {
                    self.search = None;
                }
            }
            KeyCode::Enter if !search.query.trim().is_empty() => {
                self.generation += 1;
                search.generation = self.generation;
                search.editing = false;
                search.results = None;
                search.selected = 0;
                return vec![Effect::Search {
                    generation: search.generation,
                    text: search.query.trim().to_owned(),
                }];
            }
            KeyCode::Backspace => {
                search.query.pop();
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                search.query.push(c)
            }
            _ => {}
        }
        Vec::new()
    }
}

/// Moves the form's date by `days` and `months`, from the date typed (or
/// today when it can't be read). Always true: the key was used.
fn step_date(form: &mut Form, today: NaiveDate, days: i64, months: i32) -> bool {
    let day = parse_date(&form.values[DATE], today).unwrap_or(today);
    let day = add_months(day, months) + Duration::days(days);
    form.values[DATE] = day.format("%Y-%m-%d").to_string();
    true
}

/// Moves the start time by `minutes`: steps of 15 land on the quarter
/// hours. An end time typed (`14:00-15:30`) moves with it. An empty time
/// (all day) becomes 09:00.
fn step_time(form: &mut Form, minutes: i64) -> bool {
    let text = form.values[TIME].trim();
    let clock = |m: i64| {
        let m = m.rem_euclid(24 * 60);
        format!("{:02}:{:02}", m / 60, m % 60)
    };
    let Ok((start, length)) = parse_time_span(text) else {
        form.values[TIME] = "09:00".to_owned();
        return true;
    };
    let now = i64::from(start.num_seconds_from_midnight() / 60);
    let next = match minutes {
        15 => (now / 15 + 1) * 15,
        -15 => ((now + 14) / 15 - 1) * 15,
        step => now + step,
    };
    form.values[TIME] = match length {
        Some(length) => format!("{}-{}", clock(next), clock(next + length.num_minutes())),
        None => clock(next),
    };
    true
}

/// The usual lengths, in minutes: whole days for an all-day event, from
/// 15 minutes up to a day otherwise.
pub fn length_steps(all_day: bool) -> Vec<i64> {
    if all_day {
        (1..=14).map(|d| d * 1440).collect()
    } else {
        vec![
            15, 30, 45, 60, 90, 120, 150, 180, 240, 300, 360, 480, 720, 1440,
        ]
    }
}

/// The length the form's event will have, in minutes: as typed, from an
/// end time typed, or the default (an hour, or a day when all day).
pub fn form_length(form: &Form) -> i64 {
    let all_day = form.values[TIME].trim().is_empty();
    parse_length(&form.values[LENGTH])
        .ok()
        .or_else(|| match parse_time_span(&form.values[TIME]) {
            Ok((_, Some(length))) if !all_day => Some(length),
            _ => None,
        })
        .map_or(if all_day { 1440 } else { 60 }, |l| l.num_minutes())
}

/// The next longer (`direction` 1) or shorter (-1) usual length: whole
/// days for an all-day event, from 15 minutes up to a day otherwise.
fn step_length(form: &mut Form, direction: i32) -> bool {
    let all_day = form.values[TIME].trim().is_empty();
    let steps = length_steps(all_day);
    // A time typed with an end (14:00-15:30) gives the length; the length
    // field takes it over.
    let mut current = parse_length(&form.values[LENGTH])
        .ok()
        .map(|l| l.num_minutes());
    if !all_day && let Ok((start, Some(length))) = parse_time_span(&form.values[TIME]) {
        form.values[TIME] = start.format("%H:%M").to_string();
        current = current.or(Some(length.num_minutes()));
    }
    let current = current.unwrap_or(if all_day { 1440 } else { 60 });
    let next = if direction > 0 {
        steps
            .iter()
            .copied()
            .find(|&s| s > current)
            .unwrap_or(steps[steps.len() - 1])
    } else {
        steps
            .iter()
            .rev()
            .copied()
            .find(|&s| s < current)
            .unwrap_or(steps[0])
    };
    form.values[LENGTH] = format_length(Duration::minutes(next));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use calendar_core::EventTiming;
    use chrono::NaiveDateTime;

    fn tz() -> Tz {
        "America/Toronto".parse().unwrap()
    }

    fn date(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn press(code: KeyCode) -> Msg {
        Msg::Key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn typed(state: &mut State, text: &str) {
        for c in text.chars() {
            state.update(press(KeyCode::Char(c)));
        }
    }

    fn calendar(id: &str, name: &str, read_only: bool) -> Calendar {
        Calendar {
            id: id.into(),
            account_id: "local".into(),
            name: name.into(),
            color: "#2f9e44".into(),
            read_only,
        }
    }

    fn event(title: &str, start: &str, minutes: i64) -> Occurrence {
        let start = calendar_core::timing::resolve_local(
            &tz(),
            NaiveDateTime::parse_from_str(start, "%Y-%m-%d %H:%M").unwrap(),
        );
        Occurrence {
            id: title.into(),
            event_id: title.into(),
            series_id: None,
            recurrence_id: None,
            calendar_id: "personal".into(),
            title: title.into(),
            description: String::new(),
            location: String::new(),
            timing: EventTiming::Zoned {
                start,
                end: start + Duration::minutes(minutes),
                time_zone: tz(),
            },
            rrule: None,
            reminders: Vec::new(),
            sync_status: SyncStatus::Saved,
            revision: 1,
        }
    }

    /// A state on Saturday 14 November 2026 with its first load answered.
    fn ready(events: Vec<Occurrence>) -> State {
        let (mut state, effects) = State::new(tz(), date("2026-11-14"));
        let Some(Effect::Load {
            generation,
            start,
            end,
        }) = effects
            .into_iter()
            .find(|e| matches!(e, Effect::Load { .. }))
        else {
            panic!("the first view loads");
        };
        state.update(Msg::Loaded {
            generation,
            range: (start, end),
            result: Ok(events),
        });
        state.update(Msg::Calendars(Box::new(CalendarList {
            calendars: vec![
                calendar("holidays", "Holidays", true),
                calendar("personal", "Personal", false),
                calendar("work", "Work", false),
            ],
            default: Some("work".into()),
            ..Default::default()
        })));
        state
    }

    #[test]
    fn the_month_view_loads_six_weeks_and_its_neighbours() {
        let (state, effects) = State::new(tz(), date("2026-11-14"));
        assert_eq!(state.range(), (date("2026-10-26"), date("2026-12-07")));
        assert!(effects.contains(&Effect::Load {
            generation: 1,
            start: date("2026-09-14"),
            end: date("2027-01-18"),
        }));
    }

    #[test]
    fn moving_within_loaded_days_loads_nothing() {
        let mut state = ready(Vec::new());
        assert!(state.update(press(KeyCode::Down)).is_empty());
        assert_eq!(state.day, date("2026-11-21"));
        assert!(state.update(press(KeyCode::Char('w'))).is_empty());
        assert_eq!(state.range(), (date("2026-11-16"), date("2026-11-23")));
        // Months later: a new load.
        for _ in 0..3 {
            state.update(press(KeyCode::Char('m')));
            state.update(press(KeyCode::PageDown));
        }
        assert_eq!(state.day, date("2027-02-21"));
        assert!(state.requested.is_some());
    }

    #[test]
    fn results_of_older_loads_are_dropped() {
        let mut state = ready(vec![event("Old", "2026-11-14 10:00", 30)]);
        let first = state.update(press(KeyCode::Char('r')));
        let second = state.update(press(KeyCode::Char('r')));
        let generation = |effects: &[Effect]| {
            effects.iter().find_map(|e| match e {
                Effect::Load { generation, .. } => Some(*generation),
                _ => None,
            })
        };
        let range = state.requested.unwrap();
        state.update(Msg::Loaded {
            generation: generation(&first).unwrap(),
            range,
            result: Ok(Vec::new()),
        });
        assert_eq!(state.events.len(), 1, "a stale answer changes nothing");
        state.update(Msg::Loaded {
            generation: generation(&second).unwrap(),
            range,
            result: Ok(Vec::new()),
        });
        assert!(state.events.is_empty());
    }

    #[test]
    fn keys_switch_views_and_select_events() {
        let mut state = ready(vec![
            event("Standup", "2026-11-14 09:30", 15),
            event("Lunch", "2026-11-14 12:00", 60),
        ]);
        state.update(press(KeyCode::Char('D')));
        assert_eq!(state.view, View::Day);
        assert_eq!(state.selected_event().unwrap().title, "Standup");
        state.update(press(KeyCode::Down));
        state.update(press(KeyCode::Down));
        assert_eq!(
            state.selected_event().unwrap().title,
            "Lunch",
            "stops at the last"
        );
        state.update(press(KeyCode::Enter));
        assert!(matches!(&state.overlay, Overlay::Details(o) if o.title == "Lunch"));
        assert!(
            state.update(press(KeyCode::Char('q'))).is_empty(),
            "q closes the details"
        );
        assert!(matches!(state.overlay, Overlay::None));

        state.update(press(KeyCode::Right));
        state.update(press(KeyCode::Char('t')));
        assert_eq!(state.day, date("2026-11-14"));
        state.update(press(KeyCode::Char('a')));
        assert_eq!(state.list().len(), 2);
        assert_eq!(state.update(press(KeyCode::Char('q'))), vec![Effect::Quit]);
    }

    #[test]
    fn the_form_creates_an_event_in_the_default_calendar() {
        let mut state = ready(Vec::new());
        state.update(press(KeyCode::Char('n')));
        state.update(press(KeyCode::Enter));
        assert!(
            matches!(&state.overlay, Overlay::Form(f) if f.error.as_deref() == Some("Give the event a title."))
        );
        typed(&mut state, "Dentist");
        state.update(press(KeyCode::Tab)); // date: prefilled with the selected day
        state.update(press(KeyCode::Tab));
        typed(&mut state, "25:00");
        // Enter on the time and length moves on; on the calendar it saves.
        state.update(press(KeyCode::Enter));
        state.update(press(KeyCode::Enter));
        state.update(press(KeyCode::Enter));
        let Overlay::Form(form) = &state.overlay else {
            panic!()
        };
        assert!(
            form.error
                .as_deref()
                .unwrap()
                .starts_with("“25:00” is not a time")
        );
        state.update(press(KeyCode::BackTab));
        state.update(press(KeyCode::BackTab)); // back to the time
        for _ in 0..5 {
            state.update(press(KeyCode::Backspace));
        }
        typed(&mut state, "2pm");
        state.update(press(KeyCode::Tab));
        typed(&mut state, "45m");
        state.update(press(KeyCode::Tab));
        state.update(press(KeyCode::Left)); // Work → Personal
        let effects = state.update(press(KeyCode::Enter));
        let [Effect::Create(draft)] = effects.as_slice() else {
            panic!("{effects:?}")
        };
        assert_eq!(draft.title, "Dentist");
        assert_eq!(draft.calendar_id, "personal");
        let EventTiming::Zoned { start, end, .. } = draft.timing else {
            panic!()
        };
        assert_eq!(end - start, Duration::minutes(45));
        assert_eq!(
            start.with_timezone(&tz()).naive_local().to_string(),
            "2026-11-14 14:00:00"
        );
    }

    #[test]
    fn a_saved_event_closes_the_form_and_reloads() {
        let mut state = ready(Vec::new());
        state.update(press(KeyCode::Char('n')));
        let event = CalendarEvent {
            id: "e".into(),
            calendar_id: "work".into(),
            title: "Dentist".into(),
            description: String::new(),
            location: String::new(),
            timing: event("x", "2026-11-20 14:00", 30).timing,
            recurrence: None,
            series: None,
            reminders: Vec::new(),
            sync_status: SyncStatus::PendingSync,
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        };
        let effects = state.update(Msg::Created(Ok(Box::new(event))));
        assert!(matches!(state.overlay, Overlay::None));
        assert_eq!(state.day, date("2026-11-20"));
        assert_eq!(
            state.message.as_deref(),
            Some("Added “Dentist” to Work. It uploads shortly.")
        );
        assert!(effects.contains(&Effect::Changed));
        assert!(effects.iter().any(|e| matches!(e, Effect::Load { .. })));
    }

    #[test]
    fn search_runs_on_enter_and_lists_results() {
        let mut state = ready(Vec::new());
        state.update(press(KeyCode::Char('/')));
        typed(&mut state, "dent");
        let effects = state.update(press(KeyCode::Enter));
        let [Effect::Search { generation, text }] = effects.as_slice() else {
            panic!("{effects:?}")
        };
        assert_eq!(text, "dent");
        state.update(Msg::Found {
            generation: *generation,
            result: Ok(vec![event("Dentist", "2026-12-01 09:00", 30)]),
        });
        assert_eq!(state.selected_event().unwrap().title, "Dentist");
        assert!(
            state.update(press(KeyCode::Esc)).is_empty(),
            "Esc leaves the search"
        );
        assert!(state.search.is_none());
    }

    #[test]
    fn sync_reports_update_the_status_and_reload_on_changes() {
        let mut state = ready(Vec::new());
        state.update(Msg::Sync(SyncEvent::Syncing {
            account_id: "a".into(),
        }));
        assert!(state.syncing.contains("a"));
        let effects = state.update(Msg::Sync(SyncEvent::Synced {
            account_id: "a".into(),
            changed: true,
        }));
        assert!(state.syncing.is_empty());
        assert!(effects.contains(&Effect::Statuses));
        assert!(effects.iter().any(|e| matches!(e, Effect::Load { .. })));
    }

    fn repeating(title: &str, start: &str) -> Occurrence {
        let mut o = event(title, start, 15);
        o.series_id = Some("series".into());
        o.rrule = Some("FREQ=DAILY".into());
        o.id = format!("series::{start}");
        o
    }

    fn key(c: char) -> Msg {
        press(KeyCode::Char(c))
    }

    #[test]
    fn editing_keeps_what_the_form_does_not_change() {
        let mut floating = event("Yoga", "2026-11-14 10:00", 30);
        floating.timing = EventTiming::Floating {
            start: NaiveDateTime::parse_from_str("2026-11-14 10:00", "%Y-%m-%d %H:%M").unwrap(),
            end: NaiveDateTime::parse_from_str("2026-11-14 10:30", "%Y-%m-%d %H:%M").unwrap(),
        };
        floating.description = "Bring a mat.".into();
        let mut state = ready(vec![floating.clone()]);
        state.update(key('d'));
        state.update(key('e'));
        let Overlay::Form(form) = &state.overlay else {
            panic!("the form opens")
        };
        assert_eq!(
            form.values,
            ["Yoga", "2026-11-14", "10:00", "30m", "", ""].map(String::from)
        );
        typed(&mut state, " class");
        let effects = state.update(press(KeyCode::Enter));
        let [Effect::Update { id, draft, scope }] = effects.as_slice() else {
            panic!("{effects:?}")
        };
        assert_eq!((id.as_str(), *scope), ("Yoga", Scope::Event));
        assert_eq!(draft.title, "Yoga class");
        assert_eq!(
            draft.timing, floating.timing,
            "untouched times stay floating"
        );
        assert_eq!(draft.description, "Bring a mat.");
        assert_eq!(draft.calendar_id, "personal");
        assert_eq!(draft.reminders, None, "reminders are kept");
    }

    #[test]
    fn a_changed_time_is_read_from_the_form() {
        let mut state = ready(vec![event("Call", "2026-11-14 10:00", 30)]);
        state.update(key('d'));
        state.update(key('e'));
        state.update(press(KeyCode::Tab));
        state.update(press(KeyCode::Tab));
        for _ in 0..5 {
            state.update(press(KeyCode::Backspace));
        }
        typed(&mut state, "11:15");
        state.update(press(KeyCode::Enter)); // on to the length
        state.update(press(KeyCode::Enter)); // on to the calendar
        let effects = state.update(press(KeyCode::Enter));
        let [Effect::Update { draft, .. }] = effects.as_slice() else {
            panic!("{effects:?}")
        };
        let EventTiming::Zoned { start, end, .. } = draft.timing else {
            panic!()
        };
        assert_eq!(
            start.with_timezone(&tz()).format("%H:%M").to_string(),
            "11:15"
        );
        assert_eq!(end - start, Duration::minutes(30), "the length stays");
    }

    #[test]
    fn repeating_events_ask_which_occurrences_to_change() {
        let mut state = ready(vec![repeating("Standup", "2026-11-14 09:30")]);
        state.update(key('d'));
        state.update(key('e'));
        typed(&mut state, "!");
        assert!(state.update(press(KeyCode::Enter)).is_empty());
        assert!(matches!(state.overlay, Overlay::Choose(_)));
        // Esc goes back to the form, as it was.
        state.update(press(KeyCode::Esc));
        let Overlay::Form(form) = &state.overlay else {
            panic!("back to the form")
        };
        assert_eq!(form.values[TITLE], "Standup!");
        state.update(press(KeyCode::Enter));
        let effects = state.update(key('f'));
        let [Effect::Update { id, draft, scope }] = effects.as_slice() else {
            panic!("{effects:?}")
        };
        assert_eq!(*scope, Scope::Following);
        assert_eq!(id, "series::2026-11-14 09:30");
        assert_eq!(
            draft.rrule.as_deref(),
            Some("FREQ=DAILY"),
            "the rule is unchanged"
        );
        assert!(matches!(&state.overlay, Overlay::Form(f) if f.saving));
    }

    #[test]
    fn deleting_asks_first() {
        let mut state = ready(vec![
            event("Lunch", "2026-11-14 12:00", 60),
            repeating("Standup", "2026-11-14 09:30"),
        ]);
        state.update(key('d'));
        state.update(press(KeyCode::Down)); // Lunch, after the 09:30 standup
        state.update(key('x'));
        assert!(state.update(key('n')).is_empty(), "n keeps it");
        assert!(matches!(state.overlay, Overlay::None));
        state.update(press(KeyCode::Delete));
        assert_eq!(
            state.update(key('y')),
            vec![Effect::Delete {
                id: "Lunch".into(),
                scope: Scope::Event,
                title: "Lunch".into(),
            }]
        );
        // A repeating event, from its details.
        state.update(press(KeyCode::Up));
        state.update(press(KeyCode::Enter));
        state.update(key('x'));
        assert!(state.update(key('y')).is_empty(), "y means nothing here");
        let effects = state.update(key('o'));
        assert!(matches!(
            effects.as_slice(),
            [Effect::Delete {
                scope: Scope::Occurrence,
                ..
            }]
        ));
    }

    #[test]
    fn read_only_events_are_not_offered_for_changes() {
        let mut holiday = event("Holiday", "2026-11-14 00:00", 60);
        holiday.calendar_id = "holidays".into();
        let mut state = ready(vec![holiday]);
        state.update(key('d'));
        state.update(key('e'));
        assert!(matches!(state.overlay, Overlay::None));
        assert_eq!(state.message.as_deref(), Some("“Holidays” is read-only."));
        state.update(key('x'));
        assert!(matches!(state.overlay, Overlay::None));
    }

    #[test]
    fn results_of_edits_and_deletions_reload_the_view() {
        let mut state = ready(vec![event("Call", "2026-11-14 10:00", 30)]);
        state.update(key('d'));
        state.update(key('e'));
        state.update(press(KeyCode::Enter));
        state.update(Msg::Updated(Err("the calendar “Work” is read-only".into())));
        assert!(matches!(&state.overlay, Overlay::Form(f) if !f.saving && f.error.is_some()));
        state.update(press(KeyCode::Enter));
        let mut saved = event("Call", "2026-11-16 10:00", 30);
        saved.sync_status = SyncStatus::PendingSync;
        let effects = state.update(Msg::Updated(Ok(Box::new(saved))));
        assert!(matches!(state.overlay, Overlay::None));
        assert_eq!(state.day, date("2026-11-16"), "the view follows the event");
        assert_eq!(
            state.message.as_deref(),
            Some("Saved “Call”. It uploads shortly.")
        );
        assert!(effects.contains(&Effect::Changed));

        let effects = state.update(Msg::Deleted {
            title: "Call".into(),
            result: Ok(false),
        });
        assert_eq!(state.message.as_deref(), Some("Deleted “Call”."));
        assert!(!effects.contains(&Effect::Changed), "nothing to upload");
        assert!(effects.iter().any(|e| matches!(e, Effect::Load { .. })));
    }

    #[test]
    fn a_repeating_event_moves_to_another_calendar_as_a_whole() {
        let mut state = ready(vec![repeating("Standup", "2026-11-14 09:30")]);
        state.update(key('d'));
        state.update(key('e'));
        for _ in 0..4 {
            state.update(press(KeyCode::Tab));
        }
        state.update(press(KeyCode::Right)); // Personal → Work
        state.update(press(KeyCode::Enter));
        let Overlay::Choose(choice) = &state.overlay else {
            panic!("asks first")
        };
        assert!(choice.moves());
        assert!(state.update(key('o')).is_empty(), "not for one occurrence");
        assert!(
            state.update(key('f')).is_empty(),
            "nor for the following ones"
        );
        let effects = state.update(key('a'));
        let [Effect::Update { draft, scope, .. }] = effects.as_slice() else {
            panic!("{effects:?}")
        };
        assert_eq!(
            (draft.calendar_id.as_str(), *scope),
            ("work", Scope::Series)
        );
    }

    fn in_calendar(mut o: Occurrence, calendar_id: &str) -> Occurrence {
        o.calendar_id = calendar_id.into();
        o
    }

    #[test]
    fn the_picker_hides_and_shows_calendars() {
        let mut state = ready(vec![
            event("Dentist", "2026-11-14 09:00", 30),
            in_calendar(event("Review", "2026-11-14 10:00", 30), "work"),
        ]);
        state.update(Msg::Calendars(Box::new(CalendarList {
            calendars: state.calendars.clone(),
            groups: vec![Group {
                name: "Job".into(),
                calendar_ids: vec!["work".into()],
            }],
            visibility: {
                let mut v = Visibility::default();
                v.set(&HashMap::from([("holidays".to_owned(), false)]));
                v
            },
            ..CalendarList::default()
        })));
        assert_eq!(state.hidden_count(), 1);
        state.update(key('c'));
        // Rows: All, Job, then Holidays, Personal, Work.
        assert_eq!(state.picker_rows().len(), 5);
        for _ in 0..3 {
            state.update(press(KeyCode::Down));
        }
        let effects = state.update(key(' '));
        assert_eq!(
            effects,
            [Effect::SaveVisibility(HashMap::from([(
                "personal".to_owned(),
                false
            )]))]
        );
        state.update(key('d'));
        assert!(
            matches!(state.overlay, Overlay::Calendars(_)),
            "d is not a view key here"
        );
        assert_eq!(state.on_day(date("2026-11-14")).len(), 1);
        assert_eq!(state.events[0].title, "Review");

        // The group: exactly its calendars.
        state.update(press(KeyCode::Home));
        state.update(press(KeyCode::Down));
        let effects = state.update(press(KeyCode::Enter));
        let [Effect::SaveVisibility(changes)] = effects.as_slice() else {
            panic!("{effects:?}")
        };
        assert_eq!(changes.len(), 3);
        assert_eq!(state.selection(), Selection::Group(0));
        // All calendars.
        state.update(press(KeyCode::Up));
        state.update(press(KeyCode::Enter));
        assert_eq!(state.selection(), Selection::All);
        assert_eq!(state.events.len(), 2);
        state.update(press(KeyCode::Esc));
        assert!(matches!(state.overlay, Overlay::None));

        // A failed save says so; the choice stays.
        state.update(Msg::VisibilitySaved(Err("disk full".into())));
        assert_eq!(
            state.message.as_deref(),
            Some("Could not save which calendars are shown: disk full")
        );
    }

    #[test]
    fn hidden_calendars_are_not_searched_or_listed() {
        let mut state = ready(vec![in_calendar(
            event("Review", "2026-11-15 10:00", 30),
            "work",
        )]);
        state.update(key('c'));
        for _ in 0..3 {
            state.update(press(KeyCode::Down)); // Work (no groups here)
        }
        state.update(key(' '));
        state.update(key('c'));
        state.update(key('a'));
        assert!(state.list().is_empty());
        state.update(key('/'));
        typed(&mut state, "review");
        let effects = state.update(press(KeyCode::Enter));
        let [Effect::Search { generation, .. }] = effects.as_slice() else {
            panic!("{effects:?}")
        };
        state.update(Msg::Found {
            generation: *generation,
            result: Ok(vec![in_calendar(
                event("Review", "2026-11-15 10:00", 30),
                "work",
            )]),
        });
        assert!(state.selected_event().is_none());

        // Adding to a hidden calendar says where the event went.
        state.update(press(KeyCode::Esc));
        state.update(key('n'));
        let created = CalendarEvent {
            id: "e".into(),
            calendar_id: "work".into(),
            title: "Retro".into(),
            description: String::new(),
            location: String::new(),
            timing: event("x", "2026-11-20 14:00", 30).timing,
            recurrence: None,
            series: None,
            reminders: Vec::new(),
            sync_status: SyncStatus::Saved,
            revision: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        };
        state.update(Msg::Created(Ok(Box::new(created))));
        assert_eq!(
            state.message.as_deref(),
            Some("Added “Retro” to Work. That calendar is hidden: press c to show it.")
        );
    }

    #[test]
    fn the_agenda_starts_at_the_selected_day() {
        let mut state = ready(Vec::new());
        state.update(press(KeyCode::Down)); // Saturday 21, in the month
        state.update(key('a'));
        assert_eq!(state.agenda_start, date("2026-11-21"));
        // Moving within the agenda keeps its first day; coming back from
        // another view starts it again at the selected day.
        state.update(key('m'));
        state.update(press(KeyCode::Right));
        state.update(key('a'));
        assert_eq!(state.agenda_start, date("2026-11-22"));
    }

    #[test]
    fn weeks_can_start_on_sunday() {
        let (state, _) = State::with_week_start(tz(), date("2026-11-14"), Weekday::Sun);
        assert_eq!(state.range(), (date("2026-11-01"), date("2026-12-06")));
        let (mut state, _) = State::with_week_start(tz(), date("2026-11-14"), Weekday::Sun);
        state.update(key('w'));
        assert_eq!(state.range(), (date("2026-11-08"), date("2026-11-15")));
    }

    #[test]
    fn the_theme_picker_previews_saves_and_goes_back() {
        let mut state = ready(Vec::new());
        state.themes = crate::theme::Library::new(None).entries(crate::theme::Depth::True);
        state.config_dir = Some("/config".into());
        state.update(press(KeyCode::Char('T')));
        assert!(matches!(state.overlay, Overlay::Themes { selected: 0, .. }));
        state.update(press(KeyCode::Down));
        state.update(press(KeyCode::Down));
        assert_eq!(state.theme.id, "classic-terminal", "previewed");
        let effects = state.update(press(KeyCode::Enter));
        assert_eq!(
            effects,
            [Effect::SaveTheme {
                dir: "/config".into(),
                id: "classic-terminal".into()
            }]
        );
        assert!(matches!(state.overlay, Overlay::None));
        state.update(Msg::ThemeSaved(Ok(())));
        assert_eq!(state.message.as_deref(), Some("Theme: Classic Terminal."));
        // Esc goes back to the theme before.
        state.update(press(KeyCode::Char('T')));
        state.update(press(KeyCode::Up));
        assert_eq!(state.theme.id, "quiet-grid");
        assert!(state.update(press(KeyCode::Esc)).is_empty());
        assert_eq!(state.theme.id, "classic-terminal");
        // t is still today.
        assert!(matches!(state.overlay, Overlay::None));
        state.update(key('t'));
        assert!(matches!(state.overlay, Overlay::None));
    }

    #[test]
    fn h_toggles_working_hours_in_the_day_and_week() {
        let mut state = ready(Vec::new());
        assert_eq!(state.day_hours, DayHours::Full);
        assert!(
            state.update(press(KeyCode::Char('H'))).is_empty(),
            "not in the month"
        );
        state.update(key('d'));
        assert_eq!(
            state.update(press(KeyCode::Char('H'))),
            [Effect::SaveDayHours(DayHours::Work)]
        );
        assert_eq!(state.day_hours.hours(), (8, 18));
        state.update(key('w'));
        assert_eq!(
            state.update(press(KeyCode::Char('H'))),
            [Effect::SaveDayHours(DayHours::Full)]
        );
        // h alone is still the previous day.
        let day = state.day;
        state.update(key('h'));
        assert_eq!(state.day, day - Duration::days(1));
        assert_eq!(state.day_hours, DayHours::Full);
        state.update(Msg::DayHoursSaved(Err("locked".into())));
        assert_eq!(
            state.message.as_deref(),
            Some("Could not save the hours shown: locked")
        );
    }

    fn ctrl(c: char) -> Msg {
        Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
    }

    #[test]
    fn the_palette_finds_and_runs_commands() {
        let mut state = ready(vec![event("Standup", "2026-11-14 09:30", 15)]);
        state.themes = crate::theme::Library::new(None).entries(crate::theme::Depth::True);
        for open in [key('?'), key(':'), ctrl('k')] {
            state.update(open);
            assert!(matches!(state.overlay, Overlay::Palette { .. }));
            state.update(press(KeyCode::Esc));
            assert!(matches!(state.overlay, Overlay::None));
        }
        // Letters are typed, not keys: "wk vw" finds the week view.
        state.update(key(':'));
        typed(&mut state, "wk vw");
        assert_eq!(state.view, View::Month);
        let Overlay::Palette { query, .. } = &state.overlay else {
            panic!()
        };
        assert_eq!(state.palette_items(query)[0].title, "Week view");
        state.update(press(KeyCode::Enter));
        assert_eq!(state.view, View::Week);
        assert!(matches!(state.overlay, Overlay::None));

        // A date typed: go there.
        state.update(key(':'));
        typed(&mut state, "2026-12-24");
        state.update(press(KeyCode::Enter));
        assert_eq!(state.day, date("2026-12-24"));

        // Hide a calendar; choose a theme.
        state.update(ctrl('k'));
        typed(&mut state, "hide work");
        assert_eq!(
            state.update(press(KeyCode::Enter)),
            [Effect::SaveVisibility(HashMap::from([(
                "work".to_owned(),
                false
            )]))]
        );
        state.config_dir = Some("/config".into());
        state.update(ctrl('k'));
        typed(&mut state, "paper");
        let effects = state.update(press(KeyCode::Enter));
        assert_eq!(state.theme.id, "paper-ledger");
        assert!(
            matches!(effects.as_slice(), [Effect::SaveTheme { id, .. }] if id == "paper-ledger")
        );

        // Nothing matching: Enter does nothing; ↓ stays on what exists.
        state.update(key(':'));
        typed(&mut state, "zzzz");
        state.update(press(KeyCode::Down));
        assert!(state.update(press(KeyCode::Enter)).is_empty());
    }

    #[test]
    fn the_palette_offers_what_fits_now() {
        let mut state = ready(vec![event("Standup", "2026-11-14 09:30", 15)]);
        let titles = |state: &State| -> Vec<String> {
            state.commands().into_iter().map(|c| c.title).collect()
        };
        assert!(!titles(&state).contains(&"Change the selected event".to_owned()));
        assert!(!titles(&state).iter().any(|t| t.contains("working hours")));
        state.update(key('d'));
        let day = titles(&state);
        assert!(day.contains(&"Change the selected event".to_owned()));
        assert!(day.contains(&"Show working hours only".to_owned()));
        assert!(day.contains(&"Next day".to_owned()) && day.contains(&"Hide Work".to_owned()));
    }

    fn form_after(state: &mut State, field: usize, keys: &[KeyEvent]) -> String {
        state.overlay = Overlay::None;
        state.update(key('n'));
        if let Overlay::Form(form) = &mut state.overlay {
            form.focus = field;
        }
        for k in keys {
            state.update(Msg::Key(*k));
        }
        let Overlay::Form(form) = &state.overlay else {
            panic!("the form closed")
        };
        form.values[field].clone()
    }

    fn k(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn arrows_pick_the_date() {
        let mut state = ready(Vec::new()); // Saturday 14 November
        let date_after = |state: &mut State, keys: &[KeyCode]| {
            let keys: Vec<KeyEvent> = keys.iter().map(|c| k(*c)).collect();
            form_after(state, DATE, &keys)
        };
        assert_eq!(date_after(&mut state, &[KeyCode::Right]), "2026-11-15");
        assert_eq!(
            date_after(&mut state, &[KeyCode::Down, KeyCode::Left]),
            "2026-11-20"
        );
        assert_eq!(date_after(&mut state, &[KeyCode::Up]), "2026-11-07");
        assert_eq!(date_after(&mut state, &[KeyCode::PageDown]), "2026-12-14");
        assert_eq!(
            date_after(&mut state, &[KeyCode::PageUp, KeyCode::Home]),
            "2026-11-14"
        );
        // From a date typed: "fri" is Friday 20th.
        let keys: Vec<KeyEvent> = "\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}fri"
            .chars()
            .map(|c| {
                if c == '\u{8}' {
                    k(KeyCode::Backspace)
                } else {
                    k(KeyCode::Char(c))
                }
            })
            .chain([k(KeyCode::Right)])
            .collect();
        assert_eq!(form_after(&mut state, DATE, &keys), "2026-11-21");
    }

    #[test]
    fn enter_on_the_date_chooses_it_and_moves_on() {
        let mut state = ready(Vec::new());
        state.update(key('n'));
        state.update(press(KeyCode::Tab)); // the date, with its month shown
        state.update(press(KeyCode::Right));
        assert!(
            state.update(press(KeyCode::Enter)).is_empty(),
            "nothing saved"
        );
        let Overlay::Form(form) = &state.overlay else {
            panic!("the form stays open")
        };
        assert_eq!(
            (form.values[DATE].as_str(), form.focus),
            ("2026-11-15", TIME)
        );
        assert_eq!(form.error, None, "no complaint about the title");
        // The time and length the same way; from the calendar Enter saves
        // (and checks the title).
        state.update(press(KeyCode::Up));
        assert!(state.update(press(KeyCode::Enter)).is_empty());
        let Overlay::Form(form) = &state.overlay else {
            panic!()
        };
        assert_eq!((form.values[TIME].as_str(), form.focus), ("09:00", LENGTH));
        state.update(press(KeyCode::Up));
        assert!(state.update(press(KeyCode::Enter)).is_empty());
        let Overlay::Form(form) = &state.overlay else {
            panic!()
        };
        assert_eq!(
            (form.values[LENGTH].as_str(), form.focus),
            ("1h30m", CALENDAR)
        );
        state.update(press(KeyCode::Enter));
        assert!(
            matches!(&state.overlay, Overlay::Form(f) if f.error.as_deref() == Some("Give the event a title.")),
            "saving from the calendar still checks the title"
        );
    }

    #[test]
    fn arrows_step_the_time_and_length() {
        let mut state = ready(Vec::new());
        let shift = |code| KeyEvent::new(code, KeyModifiers::SHIFT);
        let typed_then = |text: &str, after: &[KeyEvent]| -> Vec<KeyEvent> {
            text.chars()
                .map(|c| k(KeyCode::Char(c)))
                .chain(after.iter().copied())
                .collect()
        };
        // Empty (all day): 09:00.
        assert_eq!(form_after(&mut state, TIME, &[k(KeyCode::Up)]), "09:00");
        // Quarter hours.
        assert_eq!(
            form_after(&mut state, TIME, &typed_then("9:10", &[k(KeyCode::Up)])),
            "09:15"
        );
        assert_eq!(
            form_after(&mut state, TIME, &typed_then("9:10", &[k(KeyCode::Down)])),
            "09:00"
        );
        assert_eq!(
            form_after(&mut state, TIME, &typed_then("9:00", &[k(KeyCode::Down)])),
            "08:45"
        );
        assert_eq!(
            form_after(&mut state, TIME, &typed_then("23:50", &[k(KeyCode::Up)])),
            "00:00"
        );
        assert_eq!(
            form_after(&mut state, TIME, &typed_then("2pm", &[shift(KeyCode::Up)])),
            "15:00"
        );
        // PgUp/PgDn: an hour (Konsole keeps Shift+↑↓ for scrolling).
        assert_eq!(
            form_after(&mut state, TIME, &typed_then("2pm", &[k(KeyCode::PageUp)])),
            "15:00"
        );
        assert_eq!(
            form_after(
                &mut state,
                TIME,
                &typed_then("2pm", &[k(KeyCode::PageDown)])
            ),
            "13:00"
        );
        // An end typed moves with the start.
        assert_eq!(
            form_after(
                &mut state,
                TIME,
                &typed_then("14:00-15:30", &[k(KeyCode::Up)])
            ),
            "14:15-15:45"
        );
        // Lengths: from the default hour, then steps.
        state.overlay = Overlay::None;
        state.update(key('n'));
        if let Overlay::Form(form) = &mut state.overlay {
            form.values[TIME] = "14:00".into();
            form.focus = LENGTH;
        }
        state.update(press(KeyCode::Up));
        state.update(press(KeyCode::Up));
        let Overlay::Form(form) = &state.overlay else {
            panic!()
        };
        assert_eq!(form.values[LENGTH], "2h");
        state.update(press(KeyCode::Down));
        state.update(press(KeyCode::Down));
        state.update(press(KeyCode::Down));
        let Overlay::Form(form) = &state.overlay else {
            panic!()
        };
        assert_eq!(form.values[LENGTH], "45m");
        // All day: whole days.
        assert_eq!(form_after(&mut state, LENGTH, &[k(KeyCode::Up)]), "2d");
        assert_eq!(form_after(&mut state, LENGTH, &[k(KeyCode::Down)]), "1d");
        // A span typed becomes start and length.
        state.overlay = Overlay::None;
        state.update(key('n'));
        if let Overlay::Form(form) = &mut state.overlay {
            form.values[TIME] = "14:00-15:30".into();
            form.focus = LENGTH;
        }
        state.update(press(KeyCode::Up));
        let Overlay::Form(form) = &state.overlay else {
            panic!()
        };
        assert_eq!(
            (form.values[TIME].as_str(), form.values[LENGTH].as_str()),
            ("14:00", "2h")
        );
        // Elsewhere ↑↓ still move between fields.
        state.update(press(KeyCode::Tab)); // the calendar
        state.update(press(KeyCode::Down));
        let Overlay::Form(form) = &state.overlay else {
            panic!()
        };
        assert_eq!(form.focus, LOCATION);
    }

    #[test]
    fn the_saved_event_stays_selected() {
        let mut state = ready(vec![
            event("Standup", "2026-11-14 09:30", 15),
            event("Lunch", "2026-11-14 12:00", 60),
        ]);
        state.update(key('d'));
        state.update(press(KeyCode::Down));
        state.update(key('e'));
        let effects = state.update(press(KeyCode::Enter));
        assert!(matches!(effects.as_slice(), [Effect::Update { .. }]));
        let mut lunch = event("Lunch", "2026-11-14 12:00", 60);
        lunch.id = "moved".into();
        let effects = state.update(Msg::Updated(Ok(Box::new(lunch.clone()))));
        let Some(Effect::Load {
            generation,
            start,
            end,
        }) = effects
            .into_iter()
            .find(|e| matches!(e, Effect::Load { .. }))
        else {
            panic!("reloads")
        };
        assert_eq!(state.selected, 0, "reset until the reload arrives");
        state.update(Msg::Loaded {
            generation,
            range: (start, end),
            result: Ok(vec![event("Standup", "2026-11-14 09:30", 15), lunch]),
        });
        assert_eq!(state.selected_event().unwrap().id, "moved");
    }
}

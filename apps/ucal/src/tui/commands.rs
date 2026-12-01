//! The command palette's commands and how a typed query finds them.
//!
//! [`State::commands`](super::state::State::commands) builds the list from
//! what can be done right now; this module only matches and ranks, as the
//! desktop app's palette does (`apps/desktop/src/services/commands.ts`).

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};

use super::state::PickerRow;

/// What running a command does.
#[derive(Debug, Clone, PartialEq)]
pub enum Run {
    /// The same as pressing this key in the view.
    Key(KeyCode, KeyModifiers),
    /// Use (and save) the theme at this index of `State::themes`.
    Theme(usize),
    /// What this row of the calendar picker does: all calendars, a group,
    /// or showing or hiding one calendar.
    Calendars(PickerRow),
    /// Select this day.
    GoTo(NaiveDate),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub title: String,
    /// Extra words that find the command (not shown).
    pub keywords: &'static str,
    /// Shown dimmed beside the title: `View`, `Event`, `Theme`, …
    pub section: &'static str,
    /// The key that does the same, for display.
    pub key: &'static str,
    pub run: Run,
}

impl Command {
    pub fn new(
        section: &'static str,
        title: impl Into<String>,
        key: &'static str,
        run: Run,
    ) -> Self {
        Self {
            title: title.into(),
            keywords: "",
            section,
            key,
            run,
        }
    }

    pub fn keywords(mut self, words: &'static str) -> Self {
        self.keywords = words;
        self
    }
}

/// Shorthand for a command that presses a plain key.
pub fn key(c: char) -> Run {
    Run::Key(KeyCode::Char(c), KeyModifiers::NONE)
}

fn word_break(c: char) -> bool {
    c.is_whitespace() || matches!(c, '-' | '/' | ':' | '(')
}

/// How well `query` matches `text`: the query as typed scores best (at a
/// word start, then earlier); otherwise its letters in order, preferring
/// runs and word starts. `None` when the letters aren't all there in order.
pub fn score(text: &str, query: &str) -> Option<f64> {
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let typed: Vec<char> = query.trim().to_lowercase().chars().collect();
    if typed.is_empty() {
        return Some(0.0);
    }
    let mut best: Option<f64> = None;
    for at in 0..text.len() {
        if text[at..].starts_with(&typed) {
            let start = at == 0 || word_break(text[at - 1]);
            let s = 100.0 + if start { 20.0 } else { 0.0 } - at as f64 * 0.1;
            best = Some(best.map_or(s, |b: f64| b.max(s)));
        }
    }
    if best.is_some() {
        return best;
    }
    let mut total = 0.0;
    let mut from = 0;
    let mut previous: Option<usize> = None;
    for c in typed.into_iter().filter(|c| !c.is_whitespace()) {
        let at = from + text[from..].iter().position(|&t| t == c)?;
        if previous.is_some_and(|p| p + 1 == at) {
            total += 3.0;
        }
        if at == 0 || word_break(text[at - 1]) {
            total += 4.0;
        }
        total -= (at - from).min(5) as f64 * 0.2;
        previous = Some(at);
        from = at + 1;
    }
    Some(total)
}

/// The commands matching every word of `query`, best first; an empty
/// query keeps the list's own order.
pub fn filter<'a>(commands: &'a [Command], query: &str) -> Vec<&'a Command> {
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return commands.iter().collect();
    }
    let mut scored: Vec<(f64, usize, &Command)> = commands
        .iter()
        .enumerate()
        .filter_map(|(i, command)| {
            let haystack = format!("{} {} {}", command.title, command.keywords, command.section);
            let mut total = 0.0;
            for word in &words {
                let in_title = score(&command.title, word);
                let anywhere = in_title.or_else(|| score(&haystack, word))?;
                total += if in_title.is_some() {
                    anywhere + 2.0
                } else {
                    anywhere
                };
            }
            Some((total, i, command))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commands(titles: &[&str]) -> Vec<Command> {
        titles
            .iter()
            .map(|t| Command::new("View", *t, "", key('x')))
            .collect()
    }

    fn titles(found: Vec<&Command>) -> Vec<&str> {
        found.into_iter().map(|c| c.title.as_str()).collect()
    }

    #[test]
    fn typed_words_find_commands_best_first() {
        let list = commands(&[
            "Next week",
            "Previous week",
            "Week view",
            "New event",
            "Search",
        ]);
        assert_eq!(titles(filter(&list, "nxt wk"))[0], "Next week");
        assert_eq!(
            titles(filter(&list, "week"))[0],
            "Week view",
            "a word start, earliest"
        );
        assert_eq!(titles(filter(&list, "new"))[0], "New event");
        assert!(filter(&list, "zzz").is_empty());
        assert_eq!(filter(&list, "  ").len(), 5, "nothing typed: all, in order");
        assert_eq!(score("Week view", "wv"), Some(8.0 - 0.2 * 4.0));
        assert_eq!(score("Week view", "zw"), None);
    }

    #[test]
    fn keywords_and_sections_find_commands_too() {
        let list = vec![
            Command::new("Theme", "Paper Ledger", "", key('x')).keywords("light"),
            Command::new("Calendars", "Hide Work", "", key('x')),
        ];
        assert_eq!(titles(filter(&list, "light")), ["Paper Ledger"]);
        assert_eq!(titles(filter(&list, "theme")), ["Paper Ledger"]);
    }
}

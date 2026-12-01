//! Themes for the full-screen view.
//!
//! A theme is a TOML file (see `docs/ucal-themes.md`): colours for a dozen
//! roles (text, muted, accent, selection, today, …) and a few style
//! choices (borders, month grid, event marker, …). Built-in themes are the
//! files in `apps/ucal/themes/`, compiled in; a person's own go in
//! `~/.config/ucal/themes/NAME.toml` and may override a built-in of the
//! same name. `extends` names the theme whose keys fill the ones left out;
//! a theme without it builds on `terminal`.
//!
//! The drawing code never names a colour: it asks for a role, such as
//! [`Theme::selected`] or [`Theme::band`].

use std::path::{Path, PathBuf};

use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::BorderType;
use serde::Deserialize;

/// The built-in themes, in the order they are listed.
pub const BUILT_IN: [(&str, &str); 11] = [
    ("terminal", include_str!("../themes/terminal.toml")),
    ("quiet-grid", include_str!("../themes/quiet-grid.toml")),
    (
        "classic-terminal",
        include_str!("../themes/classic-terminal.toml"),
    ),
    ("paper-ledger", include_str!("../themes/paper-ledger.toml")),
    (
        "compact-operator",
        include_str!("../themes/compact-operator.toml"),
    ),
    (
        "calendar-colors",
        include_str!("../themes/calendar-colors.toml"),
    ),
    (
        "weekend-contrast",
        include_str!("../themes/weekend-contrast.toml"),
    ),
    (
        "high-contrast",
        include_str!("../themes/high-contrast.toml"),
    ),
    ("week-bands", include_str!("../themes/week-bands.toml")),
    ("date-rail", include_str!("../themes/date-rail.toml")),
    ("linked-panes", include_str!("../themes/linked-panes.toml")),
];

pub const DEFAULT: &str = "terminal";

/// How many colours the terminal shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// 24-bit colour: `#rrggbb` as it is.
    True,
    /// `#rrggbb` becomes the nearest of the xterm 256 colours.
    Ansi256,
    /// `NO_COLOR` (or not a terminal): bold, dim, reverse and underline only.
    None,
}

impl Depth {
    /// From the environment: `COLORTERM=truecolor` (or `24bit`) means 24-bit.
    pub fn detect(color: bool) -> Self {
        if !color {
            return Self::None;
        }
        match std::env::var("COLORTERM").as_deref() {
            Ok("truecolor" | "24bit") => Self::True,
            _ => Self::Ansi256,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTheme {
    name: Option<String>,
    extends: Option<String>,
    #[serde(default)]
    colors: RawColors,
    #[serde(default)]
    style: RawStyle,
}

macro_rules! raw_struct {
    ($name:ident { $($field:ident),* $(,)? }) => {
        #[derive(Debug, Clone, Default, Deserialize)]
        #[serde(deny_unknown_fields)]
        struct $name {
            $($field: Option<String>,)*
        }

        impl $name {
            /// `self`, with what it leaves out taken from `base`.
            fn over(self, base: Self) -> Self {
                Self { $($field: self.$field.or(base.$field),)* }
            }
        }
    };
}

raw_struct!(RawColors {
    text,
    muted,
    background,
    accent,
    accent_text,
    selection,
    selection_text,
    today,
    border,
    grid,
    weekend_background,
    alternate_week_background,
    warning,
    error,
});

raw_struct!(RawStyle {
    borders,
    month_grid,
    event_marker,
    event_fill,
    hour_lines,
    view_label,
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonthGrid {
    /// Only a quiet rule between the weeks.
    Separators,
    /// Lines between the days too.
    Boxes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventFill {
    /// Bands and timeline blocks are filled with the calendar's colour.
    Calendar,
    /// Only a marker in the calendar's colour.
    Marker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HourLines {
    Dotted,
    Solid,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewLabel {
    /// ` MONTH ` on a filled block.
    Block,
    /// `[ MONTH ]`.
    Brackets,
}

/// A theme ready to draw with.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// The file name without `.toml`.
    pub id: String,
    pub name: String,
    pub depth: Depth,
    text: Color,
    muted: Color,
    background: Color,
    accent: Color,
    accent_text: Color,
    selection: Color,
    selection_text: Color,
    today: Color,
    border: Color,
    grid: Color,
    weekend_background: Color,
    alternate_week_background: Color,
    warning: Color,
    error: Color,
    /// `None`: no borders.
    pub borders: Option<BorderType>,
    pub month_grid: MonthGrid,
    pub event_marker: String,
    pub event_fill: EventFill,
    pub hour_lines: HourLines,
    pub view_label: ViewLabel,
}

/// Where a theme comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    BuiltIn,
    File(PathBuf),
}

/// One theme of the list: loaded, or what is wrong with it.
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: String,
    pub source: Source,
    pub theme: Result<Theme, String>,
}

/// The themes a person can choose from: the built-in ones and those in
/// `dir` (`~/.config/ucal/themes`).
pub struct Library {
    dir: Option<PathBuf>,
}

impl Library {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// The theme files in the user's directory, by id.
    fn user_files(&self) -> Vec<(String, PathBuf)> {
        let Some(dir) = &self.dir else {
            return Vec::new();
        };
        let Ok(read) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut files: Vec<(String, PathBuf)> = read
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "toml") && p.is_file())
            .filter_map(|p| Some((p.file_stem()?.to_str()?.to_owned(), p)))
            .collect();
        files.sort();
        files
    }

    /// Where theme `id` is, and its text. A user file wins over a
    /// built-in theme of the same name.
    pub fn source(&self, id: &str) -> Result<(Source, String), String> {
        if let Some((_, path)) = self.user_files().into_iter().find(|(f, _)| f == id) {
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            return Ok((Source::File(path), text));
        }
        BUILT_IN
            .iter()
            .find(|(name, _)| *name == id)
            .map(|(_, text)| (Source::BuiltIn, (*text).to_owned()))
            .ok_or_else(|| format!("There is no theme called “{id}”. `ucal themes` lists them."))
    }

    /// Every theme: built-in ones first, then the user's own.
    pub fn entries(&self, depth: Depth) -> Vec<Entry> {
        let mut ids: Vec<String> = BUILT_IN.iter().map(|(id, _)| (*id).to_owned()).collect();
        for (id, _) in self.user_files() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids.into_iter()
            .map(|id| {
                let source = self.source(&id).map_or(Source::BuiltIn, |(s, _)| s);
                let theme = self.load(&id, depth);
                Entry { id, source, theme }
            })
            .collect()
    }

    /// Theme `id`, with everything it extends.
    pub fn load(&self, id: &str, depth: Depth) -> Result<Theme, String> {
        let raw = self.raw(id, &mut Vec::new())?;
        resolve(id, raw, depth)
    }

    fn raw(&self, id: &str, seen: &mut Vec<String>) -> Result<RawTheme, String> {
        if seen.iter().any(|s| s == id) {
            seen.push(id.to_owned());
            return Err(format!(
                "Themes extend each other in a circle: {}.",
                seen.join(" → ")
            ));
        }
        seen.push(id.to_owned());
        let (source, text) = self.source(id)?;
        let place = match &source {
            Source::BuiltIn => format!("built-in theme “{id}”"),
            Source::File(path) => path.display().to_string(),
        };
        let raw: RawTheme = toml::from_str(&text).map_err(|e| {
            // toml's message starts with the place in the file.
            format!("{place}: {}", e.to_string().trim())
        })?;
        let base = match raw.extends.as_deref() {
            Some(base) => self.raw(base, seen).map_err(|e| format!("{place}: {e}"))?,
            None if id == DEFAULT => RawTheme::default(),
            None => self.raw(DEFAULT, seen)?,
        };
        Ok(RawTheme {
            // A theme's name is its own: never its base's.
            name: raw.name,
            extends: None,
            colors: raw.colors.over(base.colors),
            style: raw.style.over(base.style),
        })
    }
}

/// A colour as written in a theme: `#rrggbb`, a name, `0`–`255`, or
/// `default` (`none`): the terminal's own.
pub fn parse_color(text: &str) -> Option<Color> {
    let text = text.trim().to_ascii_lowercase();
    if let Some(hex) = text.strip_prefix('#') {
        if hex.len() != 6 {
            return None;
        }
        let rgb = u32::from_str_radix(hex, 16).ok()?;
        return Some(Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8));
    }
    if let Ok(n) = text.parse::<u8>() {
        return Some(Color::Indexed(n));
    }
    Some(match text.replace('_', "-").as_str() {
        "default" | "none" => Color::Reset,
        "black" => Color::Black,
        "red" => Color::Red,
        "green" => Color::Green,
        "yellow" => Color::Yellow,
        "blue" => Color::Blue,
        "magenta" => Color::Magenta,
        "cyan" => Color::Cyan,
        "white" => Color::Gray,
        "bright-black" | "gray" | "grey" => Color::DarkGray,
        "bright-red" => Color::LightRed,
        "bright-green" => Color::LightGreen,
        "bright-yellow" => Color::LightYellow,
        "bright-blue" => Color::LightBlue,
        "bright-magenta" => Color::LightMagenta,
        "bright-cyan" => Color::LightCyan,
        "bright-white" => Color::White,
        _ => return None,
    })
}

/// The xterm 256-colour index nearest to `r g b`: the 6×6×6 cube or the
/// grey ramp, whichever is closer.
pub fn nearest_256(r: u8, g: u8, b: u8) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let level = |v: u8| {
        LEVELS
            .iter()
            .enumerate()
            .min_by_key(|(_, l)| (i32::from(**l) - i32::from(v)).abs())
            .map_or(0, |(i, _)| i)
    };
    let (ri, gi, bi) = (level(r), level(g), level(b));
    let cube = (LEVELS[ri], LEVELS[gi], LEVELS[bi]);
    let average = (u32::from(r) + u32::from(g) + u32::from(b)) / 3;
    let grey_index = ((average.saturating_sub(8)) / 10).min(23) as u8;
    let grey = 8 + 10 * grey_index;
    let distance = |(cr, cg, cb): (u8, u8, u8)| {
        let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
        d(cr, r) + d(cg, g) + d(cb, b)
    };
    if distance((grey, grey, grey)) < distance(cube) {
        232 + grey_index
    } else {
        16 + 36 * ri as u8 + 6 * gi as u8 + bi as u8
    }
}

fn resolve(id: &str, raw: RawTheme, depth: Depth) -> Result<Theme, String> {
    let RawColors {
        text,
        muted,
        background,
        accent,
        accent_text,
        selection,
        selection_text,
        today,
        border,
        grid,
        weekend_background,
        alternate_week_background,
        warning,
        error,
    } = raw.colors;
    let color = |key: &str, value: Option<String>| -> Result<Color, String> {
        let value = value.unwrap_or_else(|| "default".to_owned());
        let color = parse_color(&value).ok_or_else(|| {
            format!(
                "colors.{key}: “{value}” is not a colour (use #rrggbb, a name such as bright-blue, 0–255 or default)"
            )
        })?;
        Ok(adapt(color, depth))
    };
    let choice = |key: &str, value: Option<String>, allowed: &[&str]| -> Result<String, String> {
        let value = value.unwrap_or_else(|| allowed[0].to_owned());
        if allowed.contains(&value.as_str()) {
            Ok(value)
        } else {
            Err(format!(
                "style.{key}: “{value}” is not one of {}",
                allowed.join(", ")
            ))
        }
    };
    let style = raw.style;
    let place = |e: String| format!("theme “{id}”: {e}");
    let borders = match choice(
        "borders",
        style.borders,
        &["rounded", "plain", "double", "thick", "none"],
    )
    .map_err(place)?
    .as_str()
    {
        "plain" => Some(BorderType::Plain),
        "double" => Some(BorderType::Double),
        "thick" => Some(BorderType::Thick),
        "none" => None,
        _ => Some(BorderType::Rounded),
    };
    Ok(Theme {
        id: id.to_owned(),
        name: raw.name.unwrap_or_else(|| id.to_owned()),
        depth,
        text: color("text", text).map_err(place)?,
        muted: color("muted", muted).map_err(place)?,
        background: color("background", background).map_err(place)?,
        accent: color("accent", accent).map_err(place)?,
        accent_text: color("accent_text", accent_text).map_err(place)?,
        selection: color("selection", selection).map_err(place)?,
        selection_text: color("selection_text", selection_text).map_err(place)?,
        today: color("today", today).map_err(place)?,
        border: color("border", border).map_err(place)?,
        grid: color("grid", grid).map_err(place)?,
        weekend_background: color("weekend_background", weekend_background).map_err(place)?,
        alternate_week_background: color("alternate_week_background", alternate_week_background)
            .map_err(place)?,
        warning: color("warning", warning).map_err(place)?,
        error: color("error", error).map_err(place)?,
        borders,
        month_grid: match choice("month_grid", style.month_grid, &["separators", "boxes"])
            .map_err(place)?
            .as_str()
        {
            "boxes" => MonthGrid::Boxes,
            _ => MonthGrid::Separators,
        },
        event_marker: style.event_marker.unwrap_or_else(|| "▌".to_owned()),
        event_fill: match choice("event_fill", style.event_fill, &["marker", "calendar"])
            .map_err(place)?
            .as_str()
        {
            "calendar" => EventFill::Calendar,
            _ => EventFill::Marker,
        },
        hour_lines: match choice("hour_lines", style.hour_lines, &["dotted", "solid", "none"])
            .map_err(place)?
            .as_str()
        {
            "solid" => HourLines::Solid,
            "none" => HourLines::None,
            _ => HourLines::Dotted,
        },
        view_label: match choice("view_label", style.view_label, &["brackets", "block"])
            .map_err(place)?
            .as_str()
        {
            "block" => ViewLabel::Block,
            _ => ViewLabel::Brackets,
        },
    })
}

/// `color` as this terminal can show it.
fn adapt(color: Color, depth: Depth) -> Color {
    match (color, depth) {
        (_, Depth::None) => Color::Reset,
        (Color::Rgb(r, g, b), Depth::Ansi256) => Color::Indexed(nearest_256(r, g, b)),
        (color, _) => color,
    }
}

impl Theme {
    /// The built-in default, for when nothing else loads.
    pub fn fallback(depth: Depth) -> Self {
        Library::new(None)
            .load(DEFAULT, depth)
            .expect("the built-in default theme is valid")
    }

    fn colors(&self) -> bool {
        self.depth != Depth::None
    }

    /// The whole screen: text on the background.
    pub fn base(&self) -> Style {
        Style::new().fg(self.text).bg(self.background)
    }

    pub fn text(&self) -> Style {
        Style::new().fg(self.text)
    }

    pub fn bold(&self) -> Style {
        self.text().add_modifier(Modifier::BOLD)
    }

    pub fn muted(&self) -> Style {
        if self.colors() {
            Style::new().fg(self.muted)
        } else {
            Style::new().add_modifier(Modifier::DIM)
        }
    }

    /// Headings and the current view's tab.
    pub fn accent(&self) -> Style {
        Style::new().fg(self.accent).add_modifier(Modifier::BOLD)
    }

    /// The view's label (` MONTH `, `[ MONTH ]`).
    pub fn label(&self) -> Style {
        match self.view_label {
            ViewLabel::Block if self.colors() && self.accent != Color::Reset => Style::new()
                .fg(self.accent_text)
                .bg(self.accent)
                .add_modifier(Modifier::BOLD),
            ViewLabel::Block => Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD),
            ViewLabel::Brackets => self.accent(),
        }
    }

    pub fn label_text(&self, name: &str) -> String {
        match self.view_label {
            ViewLabel::Block => format!(" {name} "),
            ViewLabel::Brackets => format!("[ {name} ]"),
        }
    }

    /// The selected date or event. `selection = "default"` with
    /// `selection_text = "default"` means reverse video.
    pub fn selected(&self) -> Style {
        if !self.colors() || (self.selection == Color::Reset && self.selection_text == Color::Reset)
        {
            return Style::new().add_modifier(Modifier::REVERSED);
        }
        Style::new()
            .fg(self.selection_text)
            .bg(self.selection)
            .add_modifier(Modifier::BOLD)
    }

    /// Today's date: underlined, in its own colour.
    pub fn today(&self) -> Style {
        let style = Style::new().add_modifier(Modifier::UNDERLINED | Modifier::BOLD);
        if self.colors() {
            style.fg(self.today)
        } else {
            style
        }
    }

    pub fn border(&self) -> Style {
        if self.colors() {
            Style::new().fg(self.border)
        } else {
            Style::new()
        }
    }

    /// The month's week rules, hour lines and separators.
    pub fn grid(&self) -> Style {
        if self.colors() {
            Style::new().fg(self.grid)
        } else {
            Style::new().add_modifier(Modifier::DIM)
        }
    }

    pub fn warning(&self) -> Style {
        if self.colors() {
            Style::new().fg(self.warning)
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }

    pub fn error(&self) -> Style {
        if self.colors() {
            Style::new().fg(self.error)
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }

    /// The background of Saturdays and Sundays, if the theme shades them.
    pub fn weekend_background(&self) -> Option<Color> {
        Some(self.weekend_background).filter(|c| *c != Color::Reset)
    }

    /// The background of every other week row, if the theme shades them.
    pub fn alternate_week_background(&self) -> Option<Color> {
        Some(self.alternate_week_background).filter(|c| *c != Color::Reset)
    }

    /// A calendar's colour (`#rrggbb`), as this terminal shows it.
    pub fn calendar_color(&self, hex: &str) -> Option<Color> {
        let color = parse_color(hex).filter(|c| matches!(c, Color::Rgb(..)))?;
        self.colors().then(|| adapt(color, self.depth))
    }

    /// The marker before an event, in its calendar's colour.
    pub fn marker(&self, calendar: Option<&str>) -> Style {
        match calendar.and_then(|hex| self.calendar_color(hex)) {
            Some(color) => Style::new().fg(color),
            None => self.accent(),
        }
    }

    /// An event drawn as a band or a block. Filled with the calendar's
    /// colour (text in black or white, whichever reads better) or, with
    /// `event_fill = "marker"`, the text in the calendar's colour.
    pub fn band(&self, calendar: Option<&str>) -> Style {
        if !self.colors() {
            return Style::new().add_modifier(Modifier::UNDERLINED);
        }
        let color = calendar.and_then(|hex| self.calendar_color(hex));
        match (self.event_fill, color) {
            (EventFill::Calendar, Some(color)) => {
                let dark = calendar.is_some_and(is_light);
                let text = if dark { Color::Black } else { Color::White };
                Style::new().bg(color).fg(adapt_plain(text, self.depth))
            }
            (EventFill::Calendar, None) => Style::new().fg(self.accent_text).bg(self.accent),
            (EventFill::Marker, Some(color)) => Style::new().fg(color),
            (EventFill::Marker, None) => self.text(),
        }
    }
}

fn adapt_plain(color: Color, depth: Depth) -> Color {
    match (color, depth) {
        (Color::Black, Depth::True) => Color::Rgb(16, 16, 16),
        (Color::White, Depth::True) => Color::Rgb(250, 250, 250),
        (color, _) => color,
    }
}

/// Whether text on `hex` should be dark (perceived lightness).
fn is_light(hex: &str) -> bool {
    match parse_color(hex) {
        Some(Color::Rgb(r, g, b)) => {
            let l = 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b);
            l > 150.0
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library_with(files: &[(&str, &str)]) -> (Library, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "ucal-themes-{}-{}",
            std::process::id(),
            files.first().map_or("none", |f| f.0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(format!("{name}.toml")), text).unwrap();
        }
        (Library::new(Some(dir.clone())), dir)
    }

    #[test]
    fn every_built_in_theme_loads() {
        let library = Library::new(None);
        for (id, _) in BUILT_IN {
            for depth in [Depth::True, Depth::Ansi256, Depth::None] {
                let theme = library.load(id, depth).unwrap_or_else(|e| panic!("{e}"));
                assert_eq!(theme.id, id);
                assert!(!theme.name.is_empty());
            }
        }
        let entries = library.entries(Depth::True);
        assert_eq!(entries.len(), BUILT_IN.len());
        assert!(entries.iter().all(|e| e.theme.is_ok()));
    }

    #[test]
    fn user_themes_extend_and_override() {
        let (library, dir) = library_with(&[
            (
                "mine",
                "name = \"Mine\"\nextends = \"quiet-grid\"\n[colors]\naccent = \"#ff0000\"\n",
            ),
            ("bare", "[style]\nborders = \"none\"\n"),
            ("paper-ledger", "name = \"My paper\"\n"),
        ]);
        let mine = library.load("mine", Depth::True).unwrap();
        let quiet = library.load("quiet-grid", Depth::True).unwrap();
        assert_eq!(mine.name, "Mine");
        assert_eq!(
            mine.accent(),
            Style::new()
                .fg(Color::Rgb(255, 0, 0))
                .add_modifier(Modifier::BOLD)
        );
        assert_eq!(mine.base(), quiet.base(), "the rest from quiet-grid");
        assert_eq!(mine.event_fill, EventFill::Calendar);
        // No `extends`: the terminal theme fills in.
        let bare = library.load("bare", Depth::True).unwrap();
        assert_eq!(bare.borders, None);
        assert_eq!(bare.name, "bare", "named after its file, not its base");
        // A file named like a built-in theme replaces it.
        assert_eq!(
            library.load("paper-ledger", Depth::True).unwrap().name,
            "My paper"
        );
        let ids: Vec<String> = library
            .entries(Depth::True)
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(ids.len(), BUILT_IN.len() + 2);
        assert_eq!(&ids[BUILT_IN.len()..], ["bare", "mine"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mistakes_are_named() {
        let (library, dir) = library_with(&[
            ("a-loop", "extends = \"b-loop\"\n"),
            ("b-loop", "extends = \"a-loop\"\n"),
            ("colour", "[colors]\naccent = \"purpleish\"\n"),
            ("key", "[colors]\naccnet = \"red\"\n"),
            ("choice", "[style]\nborders = \"wavy\"\n"),
            ("orphan", "extends = \"nowhere\"\n"),
        ]);
        let error = |id| library.load(id, Depth::True).unwrap_err();
        assert!(
            error("a-loop").contains("a-loop → b-loop → a-loop"),
            "{}",
            error("a-loop")
        );
        assert!(error("colour").contains("colors.accent: “purpleish” is not a colour"));
        let key = error("key");
        assert!(key.contains("key.toml") && key.contains("accnet"), "{key}");
        assert!(error("choice").contains("style.borders: “wavy” is not one of"));
        assert!(error("orphan").contains("There is no theme called “nowhere”"));
        assert!(library.load("missing", Depth::True).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn colours_follow_the_terminal() {
        assert_eq!(parse_color("#FF8000"), Some(Color::Rgb(255, 128, 0)));
        assert_eq!(parse_color("bright-black"), Some(Color::DarkGray));
        assert_eq!(parse_color("bright_blue"), Some(Color::LightBlue));
        assert_eq!(parse_color("208"), Some(Color::Indexed(208)));
        assert_eq!(parse_color("default"), Some(Color::Reset));
        assert_eq!(parse_color("#fff"), None);
        assert_eq!(parse_color("256"), None);
        // The cube and the grey ramp.
        assert_eq!(nearest_256(255, 0, 0), 196);
        assert_eq!(nearest_256(0, 0, 0), 16);
        assert_eq!(nearest_256(128, 128, 128), 244);
        assert_eq!(nearest_256(0xf5, 0xb8, 0x3d), 215);

        let library = Library::new(None);
        let ansi = library.load("quiet-grid", Depth::Ansi256).unwrap();
        assert!(matches!(ansi.base().bg, Some(Color::Indexed(_))));
        // No colour: modifiers only.
        let plain = library.load("quiet-grid", Depth::None).unwrap();
        assert_eq!(
            plain.selected(),
            Style::new().add_modifier(Modifier::REVERSED)
        );
        assert_eq!(plain.base(), Style::new().fg(Color::Reset).bg(Color::Reset));
        assert_eq!(plain.calendar_color("#123456"), None);
        // The terminal theme selects in reverse video.
        let terminal = library.load("terminal", Depth::True).unwrap();
        assert_eq!(
            terminal.selected(),
            Style::new().add_modifier(Modifier::REVERSED)
        );
    }

    #[test]
    fn bands_read_on_their_calendar_colour() {
        let quiet = Library::new(None).load("quiet-grid", Depth::True).unwrap();
        let light = quiet.band(Some("#ffe066"));
        let dark = quiet.band(Some("#1c3d5a"));
        assert_eq!(light.bg, Some(Color::Rgb(0xff, 0xe0, 0x66)));
        assert_eq!(light.fg, Some(Color::Rgb(16, 16, 16)));
        assert_eq!(dark.fg, Some(Color::Rgb(250, 250, 250)));
    }
}

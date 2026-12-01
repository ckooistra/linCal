# Themes for `ucal`

The full-screen view of `ucal` takes its colours and a few style choices from a theme. Eleven themes are built in, and you can write your own.

- **Choose one:** press **T** in `ucal`. Moving through the list shows each theme on the calendar behind it. **Enter** keeps one and **Esc** goes back. The choice is saved in `~/.config/ucal/config.toml`.
- **List them:** `ucal themes` (the theme in use is marked with `*`).
- **See one's file:** `ucal themes show NAME`.

| Theme | |
|---|---|
| `terminal` | The default. Uses only the 16 colours of your terminal's scheme, so it follows Konsole (or any terminal), light or dark. |
| `quiet-grid` | Amber on charcoal, with quiet rules between the weeks and events filled in their calendar's colour. |
| `classic-terminal` | Cyan on deep blue, in boxes. |
| `paper-ledger` | Dark red ink on cream: a light theme. |
| `compact-operator` | Graphite and muted lime. |
| `calendar-colors` | Plum, with events filled in their calendar's colour. |
| `weekend-contrast` | Slate and mint, with Saturdays and Sundays shaded. |
| `high-contrast` | White on black with a blue selection and thick borders. |
| `week-bands` | Greens, with every other week shaded. |
| `date-rail` | Navy and coral. |
| `linked-panes` | Lavender on ink. |

## Your own themes

A theme is a TOML file in `~/.config/ucal/themes/` (or `$XDG_CONFIG_HOME/ucal/themes/`). Its file name, without `.toml`, is its id. The easiest start is a copy of a theme close to what you want:

```sh
mkdir -p ~/.config/ucal/themes
ucal themes show quiet-grid > ~/.config/ucal/themes/mine.toml
```

Then edit it, and choose it with **T** (or `theme = "mine"` in `~/.config/ucal/config.toml`). Changes are read when `ucal` starts.

A theme only needs the keys it changes. `extends` names the theme the rest comes from, and a theme without `extends` builds on `terminal`:

```toml
# ~/.config/ucal/themes/mine.toml
name = "Mine"
extends = "quiet-grid"

[colors]
accent = "#4dabf7"
selection = "#4dabf7"
today = "#ffd43b"

[style]
borders = "rounded"
```

- A file with the name of a built-in theme (such as `terminal.toml`) replaces that theme.
- Themes can extend your other themes; extending in a circle is an error.
- A theme that can't be read is marked "can't be read" in the list, with the reason in the status line. If the chosen theme can't be read, `ucal` uses `terminal` and says why. Mistakes never stop `ucal` from starting.

## Every key

`name` is the name shown in the list (the file name if left out). It is never inherited.

### `[colors]`

A colour is one of:
- `#rrggbb`;
- a terminal colour by name: `black`, `red`, `green`, `yellow`, `blue`, `magenta`, `cyan`, `white`, or the same with `bright-` (`bright-black` is grey);
- a number `0`–`255` from the terminal's 256-colour palette;
- `default` (or `none`): the terminal's own foreground or background.

| Key | Used for |
|---|---|
| `text` | Event titles and dates. |
| `muted` | Days of other months, times, hints, the hour column. |
| `background` | Behind everything. |
| `accent` | Headings, the current view's tab, popup borders, the agenda's dates. |
| `accent_text` | Text on the accent (the view's label as a block). |
| `selection` | Behind the selected date or event. With `selection_text`, `default` for both means reverse video. |
| `selection_text` | Text of the selected date or event. |
| `today` | Today's date (also underlined) and the line marking now. |
| `border` | Frames around the views and panes. |
| `grid` | Rules between weeks, lines between days, hour lines. |
| `weekend_background` | Behind Saturdays and Sundays in the month; `default` for none. |
| `alternate_week_background` | Behind every other week of the month; `default` for none. |
| `warning` | "An account needs attention". |
| `error` | Mistakes in the event form. |

Calendar colours come from your calendars, not the theme. Events show them as a marker, or as a filled band or block (see `event_fill`).

### `[style]`

| Key | Values | |
|---|---|---|
| `borders` | `rounded`, `plain`, `double`, `thick`, `none` | Frames of views, panes and popups. |
| `month_grid` | `separators`, `boxes` | Only rules between the weeks, or lines between the days too. |
| `event_marker` | any short text, such as `"▌"`, `"●"`, `"\|"`, or `""` | Before event titles, in the calendar's colour. |
| `event_fill` | `marker`, `calendar` | Events over several days, and timeline blocks: a marker and a line in the calendar's colour, or filled with it (the text then black or white, whichever reads better). |
| `hour_lines` | `dotted`, `solid`, `none` | The lines of the day and week timelines. |
| `view_label` | `brackets`, `block` | The view's name at the top left: `[ MONTH ]`, or ` MONTH ` on the accent colour. |

## Colours and terminals

- With `COLORTERM=truecolor` (Konsole and most current terminals set it), `#rrggbb` is shown as written. Otherwise each colour becomes the nearest of the 256-colour palette.
- With `NO_COLOR` set, themes keep only bold, dim, reverse video and underline.

## Other options

`~/.config/ucal/config.toml` also holds `week_start = "monday"` (the default) or `"sunday"`, for the month and week views. The hours of the day and week timelines are working hours (08:00–18:00) or the whole day: **H** switches between them, in `ucal` and in the desktop app, and the choice is shared. Either way, they widen to include the day's events.

//! Which calendars are shown: the desktop app's choices.
//!
//! The desktop app keeps them in the settings table, so both programs
//! show the same calendars:
//! - `calendarVisibility`: calendar id → shown, for calendars a person
//!   turned on or off. Without a choice a calendar is shown, except the
//!   simulated demo calendars. (Older versions kept `hiddenCalendars`, a
//!   list of ids, read when there is no `calendarVisibility`.)
//! - `calendarGroups`: named sets of calendars, `[{id, name, calendarIds}]`.
//!   Choosing one shows exactly its calendars.
//!
//! Hidden calendars still sync and still take new events; only what is
//! displayed changes.

use std::collections::{HashMap, HashSet};

use calendar_core::{Account, Calendar, ProviderKind};
use calendar_storage::Store;
use serde_json::{Map, Value};

const VISIBILITY: &str = "calendarVisibility";
const LEGACY_HIDDEN: &str = "hiddenCalendars";
const GROUPS: &str = "calendarGroups";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Visibility {
    choices: HashMap<String, bool>,
    /// Accounts whose calendars are hidden unless chosen (the demo data).
    hidden_by_default: HashSet<String>,
}

impl Visibility {
    pub fn from_settings(settings: &Map<String, Value>, accounts: &[Account]) -> Self {
        Self {
            choices: choices(settings),
            hidden_by_default: accounts
                .iter()
                .filter(|a| a.provider == ProviderKind::Simulated)
                .map(|a| a.id.clone())
                .collect(),
        }
    }

    pub fn shown(&self, calendar: &Calendar) -> bool {
        self.choices
            .get(&calendar.id)
            .copied()
            .unwrap_or(!self.hidden_by_default.contains(&calendar.account_id))
    }

    /// Records choices made here (they are saved with [`save`]).
    pub fn set(&mut self, changes: &HashMap<String, bool>) {
        self.choices
            .extend(changes.iter().map(|(id, on)| (id.clone(), *on)));
    }
}

/// The stored choices, from either setting; unreadable entries are ignored.
fn choices(settings: &Map<String, Value>) -> HashMap<String, bool> {
    if let Some(Value::Object(saved)) = settings.get(VISIBILITY) {
        return saved
            .iter()
            .filter_map(|(id, on)| Some((id.clone(), on.as_bool()?)))
            .collect();
    }
    match settings.get(LEGACY_HIDDEN) {
        Some(Value::Array(ids)) => ids
            .iter()
            .filter_map(|id| Some((id.as_str()?.to_owned(), false)))
            .collect(),
        _ => HashMap::new(),
    }
}

/// A calendar group made in the desktop app.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub calendar_ids: Vec<String>,
}

/// The stored groups, read as tolerantly as the desktop app reads them.
pub fn groups(settings: &Map<String, Value>) -> Vec<Group> {
    let Some(Value::Array(items)) = settings.get(GROUPS) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    items
        .iter()
        .filter_map(|item| {
            let id = item.get("id")?.as_str().filter(|id| !id.is_empty())?;
            let name = item.get("name")?.as_str()?;
            if !seen.insert(id) {
                return None;
            }
            let mut calendar_ids: Vec<String> = Vec::new();
            for c in item
                .get("calendarIds")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !calendar_ids.iter().any(|known| known == c) {
                    calendar_ids.push(c.to_owned());
                }
            }
            Some(Group {
                name: name.to_owned(),
                calendar_ids,
            })
        })
        .collect()
}

/// The choices that show exactly `members` (`None`: every calendar).
pub fn exactly(calendars: &[Calendar], members: Option<&[String]>) -> HashMap<String, bool> {
    calendars
        .iter()
        .map(|c| {
            let on = members.is_none_or(|m| m.contains(&c.id));
            (c.id.clone(), on)
        })
        .collect()
}

/// What the shown calendars correspond to, as the desktop app's selector
/// says it: every calendar (`All`), exactly a group's calendars, or neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    All,
    Group(usize),
    Custom,
}

pub fn selection(groups: &[Group], calendars: &[Calendar], visibility: &Visibility) -> Selection {
    let shown: HashSet<&str> = calendars
        .iter()
        .filter(|c| visibility.shown(c))
        .map(|c| c.id.as_str())
        .collect();
    if shown.len() == calendars.len() {
        return Selection::All;
    }
    let exists: HashSet<&str> = calendars.iter().map(|c| c.id.as_str()).collect();
    groups
        .iter()
        .position(|g| {
            let members: HashSet<&str> = g
                .calendar_ids
                .iter()
                .map(String::as_str)
                .filter(|id| exists.contains(id))
                .collect();
            !members.is_empty() && members == shown
        })
        .map_or(Selection::Custom, Selection::Group)
}

/// Saves `changes`, merged into the choices stored now: the desktop app
/// may have changed others meanwhile.
pub async fn save(store: &Store, changes: &HashMap<String, bool>) -> calendar_storage::Result<()> {
    let mut stored = choices(&store.settings().await?);
    stored.extend(changes.iter().map(|(id, on)| (id.clone(), *on)));
    let value: Map<String, Value> = stored
        .into_iter()
        .map(|(id, on)| (id, Value::Bool(on)))
        .collect();
    store.set_setting(VISIBILITY, &Value::Object(value)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn calendar(id: &str, account: &str) -> Calendar {
        Calendar {
            id: id.into(),
            account_id: account.into(),
            name: id.into(),
            color: "#000000".into(),
            read_only: false,
        }
    }

    fn settings(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn choices_decide_and_demo_calendars_start_hidden() {
        let accounts = [Account {
            id: "sim".into(),
            name: "Demo".into(),
            provider: ProviderKind::Simulated,
        }];
        let v = Visibility::from_settings(
            &settings(json!({"calendarVisibility": {"work": false, "demo2": true, "bad": 1}})),
            &accounts,
        );
        assert!(!v.shown(&calendar("work", "a")));
        assert!(v.shown(&calendar("home", "a")), "no choice: shown");
        assert!(!v.shown(&calendar("demo1", "sim")), "demo: hidden");
        assert!(v.shown(&calendar("demo2", "sim")));
        assert!(v.shown(&calendar("bad", "a")), "unreadable: ignored");
    }

    #[test]
    fn the_older_hidden_list_is_read() {
        let v = Visibility::from_settings(&settings(json!({"hiddenCalendars": ["work"]})), &[]);
        assert!(!v.shown(&calendar("work", "a")));
        // The newer setting wins.
        let v = Visibility::from_settings(
            &settings(json!({"hiddenCalendars": ["work"], "calendarVisibility": {}})),
            &[],
        );
        assert!(v.shown(&calendar("work", "a")));
    }

    #[test]
    fn groups_are_read_tolerantly_and_matched() {
        let groups = groups(&settings(json!({"calendarGroups": [
            {"id": "g1", "name": "Work", "color": "#ff0000", "calendarIds": ["work", "work", 3, "gone"]},
            {"id": "g1", "name": "Duplicate", "calendarIds": []},
            {"name": "No id"},
            {"id": "g2", "name": "Home", "calendarIds": ["home"]},
        ]})));
        assert_eq!(
            groups,
            [
                Group {
                    name: "Work".into(),
                    calendar_ids: vec!["work".into(), "gone".into()]
                },
                Group {
                    name: "Home".into(),
                    calendar_ids: vec!["home".into()]
                },
            ]
        );
        let calendars = [calendar("work", "a"), calendar("home", "a")];
        let mut v = Visibility::default();
        assert_eq!(selection(&groups, &calendars, &v), Selection::All);
        v.set(&exactly(&calendars, Some(&groups[0].calendar_ids)));
        assert!(v.shown(&calendars[0]) && !v.shown(&calendars[1]));
        assert_eq!(
            selection(&groups, &calendars, &v),
            Selection::Group(0),
            "a removed calendar doesn't matter"
        );
        v.set(&HashMap::from([("work".to_owned(), false)]));
        assert_eq!(selection(&groups, &calendars, &v), Selection::Custom);
    }

    #[test]
    fn saving_merges_with_what_is_stored() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let store = Store::open_in_memory().await.unwrap();
            store
                .set_setting(VISIBILITY, &json!({"a": false, "b": true}))
                .await
                .unwrap();
            save(&store, &HashMap::from([("b".to_owned(), false)]))
                .await
                .unwrap();
            let stored = store.settings().await.unwrap();
            assert_eq!(stored[VISIBILITY], json!({"a": false, "b": false}));
        });
    }
}

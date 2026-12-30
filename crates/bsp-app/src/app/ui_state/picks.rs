//! The add-ons whose way of showing a part of the app the user picked, as the file has them
//! ([`Picks`]). A newer Backspin may say more of a pick than this one can read, or a hand may have
//! broken one: such a pick is not in force here, goes back into the file as it was, and takes
//! nothing else in the file along.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ui_view::Pick;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Value", into = "Vec<Value>")]
pub struct Picks {
    pub in_force: Vec<Pick>,
    /// What this version cannot read.
    others: Vec<Value>,
}

/// The pick `value` says, if that is all it says.
fn read(value: &Value) -> Option<Pick> {
    let pick = Pick::deserialize(value).ok()?;
    (serde_json::to_value(&pick).ok().as_ref() == Some(value)).then_some(pick)
}

impl From<Value> for Picks {
    fn from(file: Value) -> Self {
        let all = match file {
            Value::Null => Vec::new(),
            Value::Array(all) => all,
            other => vec![other],
        };
        let mut own = Self::default();
        for value in all {
            match read(&value) {
                Some(pick) => own.in_force.push(pick),
                None => own.others.push(value),
            }
        }
        own
    }
}

impl From<Picks> for Vec<Value> {
    fn from(own: Picks) -> Self {
        let read = own.in_force.iter().filter_map(|pick| serde_json::to_value(pick).ok());
        read.chain(own.others).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::super::UiState;
    use super::*;

    #[test]
    fn a_pick_nobody_understands_stays_in_the_file_and_takes_no_other_setting_along() {
        let own = json!({ "area": "backspin/player", "addon": "coach", "contribution": "player" });
        let newer = json!({
            "area": "backspin/library", "addon": "table", "contribution": "wall",
            "only_while": { "selected": 2 },
        });
        let broken =
            json!({ "area": "backspin/trim", "game": 7, "addon": "a", "contribution": "b" });
        let file = json!({ "details_open": true, "areas": [newer, own, broken, "what is this"] });
        let mut state: UiState = serde_json::from_value(file).unwrap();
        assert!(state.details_open, "the rest of the file holds");
        let areas: Vec<&str> = state.areas.in_force.iter().map(|own| own.area.as_str()).collect();
        assert_eq!(areas, ["backspin/player"]);

        state.keep_areas(&[], &BTreeMap::new());
        let saved = serde_json::to_value(&state).unwrap();
        assert_eq!(saved["areas"], json!([newer, broken, "what is this"]));
        assert_eq!(serde_json::from_value::<UiState>(saved).unwrap(), state);
    }

    #[test]
    fn a_file_that_says_nothing_of_a_list_has_no_picks() {
        let no: UiState = serde_json::from_value(json!({ "areas": null })).unwrap();
        assert_eq!(no.areas, Picks::default());
        let one: UiState = serde_json::from_value(json!({ "areas": 3 })).unwrap();
        assert_eq!(one.areas.in_force, []);
    }
}

//! An add-on's settings, wherever the app shows them: the values as they hold ([`standing`]) and the
//! control of one of them ([`control`]). The app's page of an add-on draws them in its cards, the
//! player beside the clip they change.
//!
//! A change is saved at once, as everywhere in the settings; a text when the field is left or Enter
//! is pressed, so no half word is ever a value. What a user is typing is in [`Drafts`] and goes with
//! the field's focus.

use std::collections::HashMap;

use backspin_contract::decode;
use backspin_contract::link::AddonState;
use backspin_contract::package::{Setting, SettingKind, SettingValue, SettingValues};
use bsp_i18n::t;
use egui::{Response, Ui};
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::dropdown::{self, Look};
use ui_widgets::controls::number::{Number, number};
use ui_widgets::controls::{field, toggles};

/// The texts being typed, by whose they are and the setting.
#[derive(Default)]
pub struct Drafts(HashMap<(String, String), String>);

impl Drafts {
    /// Shows a field through `show` with the text being typed in it, or `said`; the finished text
    /// when the field was left.
    pub fn typed(
        &mut self,
        (owner, key): (&str, &str),
        said: &str,
        show: impl FnOnce(&mut String) -> Response,
    ) -> Option<String> {
        let key = (owner.to_owned(), key.to_owned());
        let mut text = self.0.remove(&key).unwrap_or_else(|| said.to_owned());
        let response = show(&mut text);
        if response.has_focus() {
            self.0.insert(key, text);
            return None;
        }
        (response.lost_focus() && text != said).then_some(text)
    }
}

/// The values of `addon` as they hold: `own`, the ones of a clip, over those of `game`, over what the
/// user set for all, over what it shipped with.
pub fn standing(
    addon: &AddonState,
    game: Option<&str>,
    own: Option<&SettingValues>,
) -> SettingValues {
    let read = |bytes: &[u8]| decode::<SettingValues>(bytes).unwrap_or_default();
    let mut values = read(&addon.settings.0);
    if let Some(of_game) = game.and_then(|game| addon.games.get(game)) {
        values.extend(read(&of_game.0));
    }
    values.extend(own.cloned().unwrap_or_default());
    for setting in &addon.package.setup.settings {
        if !matches!(setting.kind, SettingKind::Secret { .. }) {
            values.entry(setting.key.clone()).or_insert_with(|| setting.default.clone());
        }
    }
    values
}

/// Whether `setting` matters with these values: a switch that is off may govern it.
pub fn matters(setting: &Setting, values: &SettingValues) -> bool {
    let governs = setting.needs.as_ref().and_then(|key| values.get(key));
    governs != Some(&SettingValue::Switch(false))
}

/// The control of `setting` showing `value`, a list or a number at most `width` wide; the new value.
/// A folder, a key and a secret have none here.
pub fn control(
    ui: &mut Ui,
    drafts: &mut Drafts,
    (owner, setting): (&str, &Setting),
    value: Option<&SettingValue>,
    width: f32,
) -> Option<SettingValue> {
    let label = setting.label.as_str();
    let said = match value {
        Some(SettingValue::Text(text)) => text.as_str(),
        _ => "",
    };
    match &setting.kind {
        SettingKind::Switch => {
            let mut is_on = value == Some(&SettingValue::Switch(true));
            let changed = toggles::switch(ui, &mut is_on, label).changed();
            changed.then_some(SettingValue::Switch(is_on))
        }
        SettingKind::Number { min, max, step, unit } => {
            let current =
                if let Some(SettingValue::Number(number)) = value { *number } else { *min };
            if !unit.is_empty() {
                let ink = theme::palette(ui.ctx()).text_secondary;
                let words = egui::RichText::new(unit).font(TypeRole::Small.font()).color(ink);
                ui.label(words);
            }
            let signs = (t!("number.less", name = label), t!("number.more", name = label));
            let shown = Number {
                value: current,
                range: (*min, *max),
                step: *step,
                decimals: decimals(*step),
                name: label,
                signs: (&signs.0, &signs.1),
            };
            number(ui, &shown, tokens::ROW_STEPPER_WIDTH.min(width)).map(SettingValue::Number)
        }
        SettingKind::Choice { choices } => {
            let labels: Vec<&str> = choices.iter().map(|choice| choice.label.as_str()).collect();
            let mut at = choices.iter().position(|choice| choice.value == said).unwrap_or(0);
            let look = Look::Panel(tokens::PANEL_DROPDOWN_WIDTH.min(width));
            let changed = dropdown::choose(ui, look, &labels, &mut at, label);
            changed.then(|| {
                SettingValue::Text(choices.get(at).map(|own| own.value.clone()).unwrap_or_default())
            })
        }
        SettingKind::Text { placeholder } => drafts
            .typed((owner, &setting.key), said, |text| {
                field::row_text_field(ui, text, (placeholder, label))
            })
            .map(SettingValue::Text),
        _ => None,
    }
}

/// The decimals a step needs to be seen.
fn decimals(step: f64) -> u8 {
    if step.fract() == 0.0 {
        0
    } else if (step * 10.0).fract().abs() < 1e-9 {
        1
    } else {
        2
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::package::{Package, Setup};
    use backspin_contract::{Blob, encode};

    use super::*;

    fn values(own: &[(&str, SettingValue)]) -> SettingValues {
        own.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect()
    }

    #[test]
    fn a_value_is_the_clips_else_the_games_else_the_one_for_all_else_the_shipped_one() {
        let number = |own| SettingValue::Number(own);
        let settings = ["a", "b", "c", "d"].map(|key| Setting {
            key: key.to_owned(),
            default: number(0.0),
            ..Setting::default()
        });
        let secret = Setting {
            key: "webhook".to_owned(),
            kind: SettingKind::Secret { placeholder: String::new() },
            ..Setting::default()
        };
        let settings = settings.into_iter().chain([secret]).collect();
        let package =
            Package { setup: Setup { settings, ..Setup::default() }, ..Package::default() };
        let blob = |own: &SettingValues| Blob(encode(own));
        let all = values(&[("b", number(1.0)), ("c", number(1.0)), ("d", number(1.0))]);
        let game = values(&[("c", number(2.0)), ("d", number(2.0))]);
        let addon = AddonState {
            package,
            settings: blob(&all),
            games: [("cs2".to_owned(), blob(&game))].into(),
            ..AddonState::default()
        };
        let own = values(&[("d", number(3.0))]);
        let shown = standing(&addon, Some("cs2"), Some(&own));
        assert_eq!(
            shown,
            values(&[
                ("a", number(0.0)),
                ("b", number(1.0)),
                ("c", number(2.0)),
                ("d", number(3.0))
            ]),
            "and a secret never stands among them"
        );
        assert_eq!(standing(&addon, None, None)["c"], number(1.0));
    }

    #[test]
    fn a_setting_rests_while_the_switch_that_governs_it_is_off() {
        let longest = Setting { needs: Some("by_itself".to_owned()), ..Setting::default() };
        let with = |is_on| values(&[("by_itself", SettingValue::Switch(is_on))]);
        assert!(!matters(&longest, &with(false)) && matters(&longest, &with(true)));
    }
}

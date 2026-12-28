//! Storage's "Copies off this PC": which place off this PC gets copies of the clips
//! (`crate::Place`, plain data of the shell's), and under the row one line per picked place with
//! what it does now and the button that opens it or starts it again.
//!
//! - The list is "Only on this PC", then each place that can be picked. A pick is the shell's to
//!   carry out (`crate::PlaceAsked`): it may keep an earlier place on, since a clip that is only
//!   there would not play without it.
//! - With one place on, the row shows its name. With several, the row says how many and names them
//!   in its second line, each line under it starts with its place's name, and no entry of the list
//!   is checked.
//! - A place that is switched on but missing here has its line too, while another can be picked. No
//!   entry is checked then without a place that is on, so "Only on this PC" can be picked and
//!   switches the missing one off.

use bsp_i18n::{Text, t, text};
use bsp_model::addon::AddonId;
use egui::Ui;
use ui_theme::theme::tokens;
use ui_widgets::controls::chips::Tone;

use super::super::card::{Card, Words};
use super::super::controls;
use super::super::table::RowDef;
use crate::logic::lists::Choices;
use crate::page::{
    Action, Place, PlaceAsked, PlaceFix, PlaceState, PlaceTone, SettingsPage, Standing,
};

const ONLY_HERE: Text = text!("place.only_here");

/// The places the list offers.
fn entries(places: &[Place]) -> impl Iterator<Item = &Place> {
    places.iter().filter(|place| !matches!(place.standing, Standing::Missing(_)))
}

/// Whether a place can be picked: without one the row and its card are not there.
pub(crate) fn any_to_pick(page: &SettingsPage) -> bool {
    entries(&page.places.all).next().is_some()
}

/// The row and its lines (module doc).
pub(crate) fn row(ui: &mut Ui, page: &mut SettingsPage, card: &mut Card, def: &RowDef) {
    let is_on = |place: &&Place| matches!(place.standing, Standing::On(_));
    let on: Vec<&str> =
        page.places.all.iter().filter(is_on).map(|place| place.name.as_str()).collect();
    let choices = choices(&page.places.all, &on);
    let names = (on.len() > 1).then(|| on.join(&format!(" {} ", t!("list.join"))));
    let label = def.label.text(page);
    let words = Words::new(&label, names.as_deref()).about(t!("explain.places"));
    let picked = card.row(ui, words, tokens::SETTINGS_ROW, |ui, id| {
        controls::dropdown(ui, &choices, (&label, id), tokens::PANEL_DROPDOWN_WIDTH)
    });
    let mut asked = picked.map(|at| {
        // The first entry is this PC alone.
        let place = at.checked_sub(1).and_then(|at| entries(&page.places.all).nth(at));
        PlaceAsked::Pick(place.map(|place| place.id.clone()))
    });
    for place in &page.places.all {
        match &place.standing {
            Standing::Off => {}
            Standing::On(state) => {
                let who = (&place.id, place.name.as_str());
                asked = line(ui, card, who, state, on.len() > 1).or(asked);
            }
            Standing::Missing(words) => {
                card.line(ui, words, Tone::Warning, None);
            }
        }
    }
    if let Some(asked) = asked {
        page.request(Action::Place(asked));
    }
}

/// The list and what the row shows of it, with the names `on` picked.
fn choices(places: &[Place], on: &[&str]) -> Choices {
    let names =
        std::iter::once(ONLY_HERE.get()).chain(entries(places).map(|place| place.name.as_str()));
    let entries: Vec<(String, &'static str)> = names.map(|name| (name.to_owned(), "")).collect();
    let none_is_missing = entries.len() == places.len() + 1;
    let (current, selected) = match on {
        [] => (ONLY_HERE.get().to_owned(), none_is_missing.then_some(0)),
        [one] => ((*one).to_owned(), entries.iter().position(|(name, _)| name == one)),
        several => (t!("place.several", count = several.len()), None),
    };
    Choices { current, entries, selected }
}

/// The line of a picked place, its name before it when it `is_named`; what its button asks.
fn line(
    ui: &mut Ui,
    card: &mut Card,
    (id, name): (&AddonId, &str),
    state: &PlaceState,
    is_named: bool,
) -> Option<PlaceAsked> {
    let words = if is_named { format!("{name}: {}", state.words) } else { state.words.clone() };
    let tone = match state.tone {
        PlaceTone::Good => Tone::Success,
        PlaceTone::Quiet => Tone::Neutral,
        PlaceTone::Warning => Tone::Warning,
    };
    let (label, button, asked) = match state.fix {
        PlaceFix::Open => {
            (t!("button.open"), t!("button.open_name", name), PlaceAsked::Open(id.clone()))
        }
        PlaceFix::StartAgain => (
            t!("place.start_again"),
            t!("place.start_again_name", name),
            PlaceAsked::StartAgain(id.clone()),
        ),
    };
    card.line(ui, &words, tone, Some((label, Some(&button)))).then_some(asked)
}

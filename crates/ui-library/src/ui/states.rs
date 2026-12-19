//! What the grid shows when it has no card to show, each with its way on (UW-01):
//!
//! - no clip at all yet: the hotkey that saves one, the length it keeps and the folder clips go
//!   to, with Change folder (bsp-app opens the clip folder's setting); without a save hotkey, Set
//!   a hotkey first;
//! - only Favourites on with no favourite: back to all clips;
//! - a collection with no clip yet: how clips get in, and Go to all clips (`super::collections`);
//! - a filter or a search that leaves nothing: the sentence names what narrows the wall, and
//!   the ways on are the filters whose removal alone shows clips again
//!   (`Derived::ways_back`), each one click ("All maps", "Clear search"), then Show all clips,
//!   which drops every filter and the search.
//!
//! The loading skeleton is the grid's (`super::grid`); a clip that cannot play is its card's.

use bsp_model::settings::HotkeyAction;
use ui_theme::theme::icons;
use ui_theme::theme::tokens;
use ui_widgets::feedback::states::{self, Ways};

use super::{Action, PAGE_PADDING, Page, SettingsSection, View};
use crate::logic::derived::Narrowing;
use crate::logic::filter::Field;

/// The ways an empty wall names one by one before Show all clips (our own number: three buttons
/// at most).
const WAYS: usize = 2;
const SHOW_ALL: &str = "Show all clips";

pub(super) fn show(ui: &mut egui::Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let mut area = ui.available_rect_before_wrap().shrink2(egui::vec2(PAGE_PADDING, 0.0));
    area.min.y += tokens::SPACE_XL;
    ui_widgets::within(ui, area, |ui| {
        let only_favourites =
            page.filter.fields().eq([Field::Favourites]) && !page.filter.is_searching();
        if page.model.shown().is_empty() {
            no_clips_yet(ui, page, view);
        } else if super::collections::empty_state(ui, page) {
        } else if only_favourites {
            no_favourites(ui, page);
        } else {
            no_match(ui, page);
        }
    });
}

fn no_clips_yet(ui: &mut egui::Ui, page: &Page<'_>, view: &mut View<'_>) {
    let folder = page.clips_dir.display();
    let length = view.recording.clip_length.min(view.recording.replay_buffer);
    let title = "No clips yet";
    let hotkey = view.hotkeys.binding(HotkeyAction::SaveClip);
    let (detail, ways) = match hotkey {
        Some(hotkey) => (
            format!(
                "While a game runs, {} saves the last {length}. New clips go to {folder}.",
                hotkey.label()
            ),
            Ways::one("Change folder"),
        ),
        None => (
            format!("Set a hotkey to save the last {length} of a game. New clips go to {folder}."),
            Ways::with("Set a hotkey", &["Change folder"]),
        ),
    };
    let section = match (states::empty(ui, icons::FILM_STRIP, (title, &detail), ways), hotkey) {
        (Some(0), None) => SettingsSection::Hotkeys,
        (Some(_), _) => SettingsSection::ClipFolder,
        (None, _) => return,
    };
    view.actions.push(Action::OpenSettings(section));
}

fn no_favourites(ui: &mut egui::Ui, page: &mut Page<'_>) {
    let detail = "Star a clip with F or its star to keep it here.";
    if states::empty(ui, icons::STAR, ("No favourites yet", detail), Ways::one(SHOW_ALL)).is_some()
    {
        page.filter.favourites = false;
    }
}

/// What narrows the wall, as the sentence says it: the chips' words and the search in quotes,
/// "Counter-Strike 2, Map `de_nuke` and Favourites".
fn narrowed_by(page: &Page<'_>) -> String {
    let mut parts: Vec<String> = Vec::new();
    for chip in page.derived.chips() {
        parts.push(if chip.prefix.is_empty() {
            chip.value.clone()
        } else {
            format!("{} {}", chip.prefix, chip.value)
        });
    }
    if page.filter.is_searching() {
        parts.push(format!("\u{201c}{}\u{201d}", page.filter.search.trim()));
    }
    match parts.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => parts.concat(),
    }
}

fn way_label(narrowing: Narrowing) -> String {
    match narrowing {
        Narrowing::Search => "Clear search".to_owned(),
        Narrowing::Field(field) => field.any_label(),
    }
}

fn no_match(ui: &mut egui::Ui, page: &mut Page<'_>) {
    let detail = format!("No clip matches {}.", narrowed_by(page));
    let narrowings = page.filter.fields().count() + usize::from(page.filter.is_searching());
    let back: Vec<Narrowing> = page.derived.ways_back().iter().copied().take(WAYS).collect();
    let mut labels: Vec<String> = back.iter().copied().map(way_label).collect();
    // One filter alone is all there is to drop: its own button says so.
    if back.is_empty() || narrowings > 1 {
        labels.push(SHOW_ALL.to_owned());
    }
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let Some((first, rest)) = labels.split_first() else {
        return;
    };
    let icon =
        if page.filter.is_searching() { icons::MAGNIFYING_GLASS } else { icons::FUNNEL_SIMPLE };
    let title = ("No clips match", detail.as_str());
    let Some(clicked) = states::empty(ui, icon, title, Ways::with(first, rest)) else {
        return;
    };
    match back.get(clicked) {
        Some(Narrowing::Search) => page.filter.search.clear(),
        Some(Narrowing::Field(field)) => page.filter.drop_field(*field),
        None => {
            page.filter.clear();
            page.filter.search.clear();
        }
    }
}

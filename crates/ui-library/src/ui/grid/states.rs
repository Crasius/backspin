//! What the grid shows when it has no card to show, each with its way on (UW-01):
//!
//! - no clip at all yet: the hotkey that saves one, the length it keeps and the folder clips go
//!   to, with Change folder (bsp-app opens the clip folder's setting); without a save hotkey, Set
//!   a hotkey first;
//! - only Favourites on with no favourite: back to all clips;
//! - a line of an add-on's list with no clip yet: the add-on's words and its way back
//!   (`added::scope::empty`);
//! - a filter or a search that leaves nothing: the sentence names what narrows the wall, and
//!   the ways on are the filters whose removal alone shows clips again
//!   (`Derived::ways_back`), each one click ("All maps", "Clear search"), then Show all clips,
//!   which drops every filter and the search.
//!
//! The loading skeleton is `super::skeleton`; a clip that cannot play is its card's.

use bsp_i18n::t;
use bsp_model::settings::HotkeyAction;
use egui::{Rect, Ui, vec2};
use ui_theme::theme::icons;
use ui_theme::theme::tokens;
use ui_widgets::feedback::states::{self, Ways};

use super::super::{Action, PAGE_PADDING, Page, SettingsSection, View, added};
use super::WALL_TOP;
use crate::logic::derived::Narrowing;
use crate::logic::filter::Field;

/// The ways an empty wall names one by one before Show all clips (our own number: three buttons
/// at most).
const WAYS: usize = 2;

/// The wall without a clip to show: the add-ons' heads and why it is empty.
pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>, view: &mut View<'_>, area: Rect) {
    page.state.rail.set_shown(false);
    page.state.overlay.close();
    let top = Rect::from_min_size(
        area.min + vec2(PAGE_PADDING, WALL_TOP),
        vec2((area.width() - 2.0 * PAGE_PADDING).max(1.0), 0.0),
    );
    let heads = added::views::show_heads(ui, top, page, view);
    page.state.added.heads = heads;
    ui.add_space(heads);
    say(ui, page, view);
}

fn say(ui: &mut egui::Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let mut area = ui.available_rect_before_wrap().shrink2(egui::vec2(PAGE_PADDING, 0.0));
    area.min.y += tokens::SPACE_XL;
    ui_widgets::within(ui, area, |ui| {
        let only_favourites =
            page.filter.fields().eq([Field::Favourites]) && !page.filter.is_searching();
        if page.model.shown().is_empty() {
            no_clips_yet(ui, page, view);
        } else if added::scope::empty(ui, page) {
            // Its own words stand there.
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
    let title = t!("empty.none.title");
    let length = length.to_string();
    let folder = folder.to_string();
    let hotkey = view.hotkeys.binding(HotkeyAction::SaveClip);
    let others = [t!("empty.none.folder")];
    let (detail, ways) = match hotkey {
        Some(hotkey) => (
            t!("empty.none.with_key", key = hotkey.label(), length, folder),
            Ways::one(t!("empty.none.folder")),
        ),
        None => {
            (t!("empty.none.no_key", length, folder), Ways::with(t!("empty.none.set_key"), &others))
        }
    };
    let section = match (states::empty(ui, icons::FILM_STRIP, (title, &detail), ways), hotkey) {
        (Some(0), None) => SettingsSection::Hotkeys,
        (Some(_), _) => SettingsSection::ClipFolder,
        (None, _) => return,
    };
    view.actions.push(Action::OpenSettings(section));
}

fn no_favourites(ui: &mut egui::Ui, page: &mut Page<'_>) {
    let words = (t!("empty.favourites.title"), t!("empty.favourites.detail"));
    if states::empty(ui, icons::STAR, words, Ways::one(t!("empty.show_all"))).is_some() {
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
        parts.push(t!("empty.match.quoted", search = page.filter.search.trim()));
    }
    match parts.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            t!("list.and", left = rest.join(", "), right = last)
        }
        _ => parts.concat(),
    }
}

fn way_label(page: &Page<'_>, narrowing: Narrowing) -> String {
    match narrowing {
        Narrowing::Search => t!("empty.match.clear_search").to_owned(),
        Narrowing::Field(field) => {
            let list = page.derived.choices().0.list(field);
            list.map_or_else(|| field.any_label(), |list| list.any.clone())
        }
    }
}

fn no_match(ui: &mut egui::Ui, page: &mut Page<'_>) {
    let detail = t!("empty.match.detail", filters = narrowed_by(page));
    let narrowings = page.filter.fields().count() + usize::from(page.filter.is_searching());
    let back: Vec<Narrowing> = page.derived.ways_back().iter().copied().take(WAYS).collect();
    let mut labels: Vec<String> = back.iter().map(|way| way_label(page, *way)).collect();
    // One filter alone is all there is to drop: its own button says so.
    if back.is_empty() || narrowings > 1 {
        labels.push(t!("empty.show_all").to_owned());
    }
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let Some((first, rest)) = labels.split_first() else {
        return;
    };
    let icon =
        if page.filter.is_searching() { icons::MAGNIFYING_GLASS } else { icons::FUNNEL_SIMPLE };
    let title = (t!("empty.match.title"), detail.as_str());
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

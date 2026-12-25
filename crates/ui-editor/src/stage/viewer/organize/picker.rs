//! The list remains open after each membership change. Enter accepts the highlighted
//! result or creates a new entry when nothing matches. Esc first clears the query.
use bsp_i18n::t;
use bsp_model::clip::tags;
use egui::{Key, Modifiers, ScrollArea, Ui};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::field::{self, SearchLook};

use super::super::DETAIL_ROW;
use super::{FOLDERS, Intent, List, Organizer, TAGS, assigned, collections, heading, parts};

pub(super) fn show(
    ui: &mut Ui,
    org: &mut Organizer,
    list: List,
    tags: &[String],
    intents: &mut Vec<Intent>,
) {
    let is_tags = list == List::Tags;
    let (title, count, hint, done) = if is_tags {
        (t!("organize.tags"), tags.len(), TAGS, t!("organize.done_tags"))
    } else {
        let done = t!("organize.done_collections");
        (t!("organize.collections"), org.folders.count, FOLDERS, done)
    };
    if heading(ui, title, count, (t!("organize.done"), done)) {
        org.close();
        return;
    }
    if is_tags {
        assigned(ui, tags, intents);
    }
    ui.add_space(tokens::SPACE_M);
    let enter = ui.input(|i| i.key_pressed(Key::Enter));
    let response = field::search_field(
        ui,
        &mut org.query,
        (hint.get(), SearchLook::Header),
        ui.available_width(),
    );
    if std::mem::take(&mut org.focus) {
        response.request_focus();
        response.scroll_to_me(None);
    }
    if response.changed() {
        org.filter();
    }
    let mut moved = false;
    let entered = enter && (response.lost_focus() || response.has_focus());
    if response.has_focus() || response.lost_focus() {
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            if org.query.is_empty() {
                org.close();
            } else {
                org.open(is_tags);
            }
            return;
        }
        let arrow = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if arrow(Key::ArrowDown) {
            org.cursor = (org.cursor + 1).min(org.matches.len().saturating_sub(1));
            moved = true;
        }
        if arrow(Key::ArrowUp) {
            org.cursor = org.cursor.saturating_sub(1);
            moved = true;
        }
    }
    ui.add_space(tokens::SPACE_M);
    let multiple = is_tags && org.query.contains([',', ';']) && !org.first_matches();
    let mut picked = new_entry(ui, org, tags, is_tags, entered);
    let nav = Navigation { reset: response.changed(), moved, activate: entered && !multiple };
    if let Some(intent) = choices(ui, org, tags, is_tags, nav) {
        picked = Some(intent);
    }
    if let Some(intent) = picked {
        intents.push(intent);
        org.query.clear();
        org.focus = true;
        org.filter();
    } else if entered {
        org.focus = true;
    }
}

fn new_entry(
    ui: &mut Ui,
    org: &Organizer,
    tags: &[String],
    is_tags: bool,
    entered: bool,
) -> Option<Intent> {
    let can_create = !org.query.trim().is_empty() && !org.first_matches();
    let mut picked = None;
    let message = if is_tags { tag_limit(tags, &org.query) } else { None };
    if can_create && message.is_none() {
        let label = if is_tags { t!("organize.add_tags") } else { t!("organize.create") };
        let batch = is_tags && org.query.contains([',', ';']);
        if Button::secondary(label)
            .with_icon(icons::PLUS)
            .min_width(ui.available_width())
            .show(ui)
            .clicked()
            || (entered && (org.matches.is_empty() || batch))
        {
            picked = Some(org.create());
        }
        ui.add_space(tokens::SPACE_M);
    }
    let note = if is_tags { t!("organize.commas") } else { t!("organize.parent") };
    let palette = theme::palette(ui.ctx());
    let ink = if message.is_some() { palette.warning } else { palette.text_secondary };
    parts::words(
        ui,
        message.as_deref().unwrap_or(note),
        (TypeRole::Small.font(), ink),
        ui.available_width(),
    );
    ui.add_space(tokens::SPACE_M);
    picked
}

/// Reject a batch as a whole if the sidecar would drop a tag.
fn tag_limit(tags: &[String], query: &str) -> Option<String> {
    if tags.len() >= tags::MAX_TAGS {
        return Some(t!("organize.limit", most = tags::MAX_TAGS));
    }
    if query.is_empty() {
        return None;
    }
    let mut planned = tags.to_vec();
    for word in query.split([',', ';', '\n']) {
        if word.trim().chars().count() > tags::MAX_TAG_CHARS {
            return Some(t!("organize.limit_chars", most = tags::MAX_TAG_CHARS));
        }
        if let Some(tag) = tags::normalize_tag(word)
            && !planned.contains(&tag)
        {
            if planned.len() == tags::MAX_TAGS {
                return Some(t!("organize.limit_clip", most = tags::MAX_TAGS));
            }
            planned.push(tag);
        }
    }
    None
}

#[derive(Clone, Copy)]
struct Navigation {
    reset: bool,
    moved: bool,
    activate: bool,
}

fn choices(
    ui: &mut Ui,
    org: &Organizer,
    tags: &[String],
    is_tags: bool,
    nav: Navigation,
) -> Option<Intent> {
    let mut picked = None;
    let height = (ui.clip_rect().height() - ui.min_rect().height()).max(3.0 * DETAIL_ROW);
    let area = ScrollArea::vertical()
        .id_salt(("choices", is_tags))
        .min_scrolled_height(DETAIL_ROW)
        .max_height(height)
        .auto_shrink([false, true]);
    let area = if nav.reset {
        area.vertical_scroll_offset(0.0)
    } else if nav.moved {
        let at = f32::from(u16::try_from(org.cursor).unwrap_or(u16::MAX)) * DETAIL_ROW;
        area.vertical_scroll_offset((at - (height - DETAIL_ROW) * 0.5).max(0.0))
    } else {
        area
    };
    area.show_rows(ui, DETAIL_ROW, org.matches.len(), |ui, range| {
        for i in range {
            let Some(&at) = org.matches.get(i) else { continue };
            let active = i == org.cursor;
            if is_tags {
                let Some(t) = org.tags.by_use().get(at) else { continue };
                let checked = tags.contains(&t.tag);
                let enabled = checked || tags.len() < tags::MAX_TAGS;
                let clicked = ui
                    .add_enabled_ui(enabled, |ui| {
                        collections::choice(ui, &t.tag, checked, false, active, None)
                    })
                    .inner;
                if enabled && (clicked || (active && nav.activate)) {
                    picked = Some(Intent::Tag(t.tag.clone(), !checked));
                }
            } else if let Some(folder) = org.folders.rows.get(at) {
                if let Some(intent) = collections::folder(ui, folder, active) {
                    picked = Some(intent);
                } else if active && nav.activate {
                    picked = folder.edit().map(Intent::Membership);
                }
            }
        }
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_batch_must_fit_in_full_and_counts_only_distinct_tags() {
        let tags: Vec<_> = (1..tags::MAX_TAGS).map(|id| id.to_string()).collect();
        assert!(tag_limit(&tags, "1, Clutch, clutch").is_none());
        assert!(tag_limit(&tags, "1, Clutch, ace").is_some());
        assert!(tag_limit(&[], &"a".repeat(tags::MAX_TAG_CHARS + 1)).is_some());
    }
}

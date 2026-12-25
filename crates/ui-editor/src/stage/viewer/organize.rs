//! Quick changes and the searchable list share one card. Keep one search result (indices
//! into the library snapshots), one pending edit to undo and the open clip's membership
//! rows. Dropping the session releases all three. No library scan on a playback frame.

use bsp_i18n::{Text, t, text};
use bsp_model::clip::tags::{self, TagIndex};
use bsp_model::collection::{Collections, Edit};
use bsp_model::time::WallTime;
use bsp_store::library::ClipEntry;
use egui::{Margin, Sense, Ui, Vec2, vec2};
use std::sync::Arc;
use ui_theme::theme::fonts::TextWeight;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
mod picker;
use super::super::Stage;
use super::super::act::Intent;
use super::super::parts;
use super::collections::{self, Folders};
use ui_widgets::controls::chips;

const TAGS: Text = text!("organize.find_tag");
const FOLDERS: Text = text!("organize.find_collection");
const LIMIT: usize = 4;
#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Tags,
    Collections,
}

pub(in crate::stage) enum Undo {
    Tags(Vec<String>),
    Membership(Edit),
}

#[derive(Default)]
pub(in crate::stage) struct Organizer {
    tags: Arc<TagIndex>,
    folders: Folders,
    list: Option<List>,
    query: String,
    matches: Vec<usize>,
    cursor: usize,
    focus: bool,
    scrolled: bool,
    pub undo: Option<Undo>,
}

impl Organizer {
    pub fn sync(
        &mut self,
        tags: Arc<TagIndex>,
        folders: Option<Arc<Collections>>,
        entry: &ClipEntry,
        here: bool,
        now: WallTime,
    ) {
        let changed = !Arc::ptr_eq(&self.tags, &tags);
        self.tags = tags;
        let folders_changed = self.folders.sync(folders, entry, here, now, changed);
        if changed || folders_changed {
            let cursor = self.cursor;
            self.filter();
            self.cursor = cursor.min(self.matches.len().saturating_sub(1));
        }
    }

    pub fn follow(&mut self, previous: &Self) {
        if let Some(list) = previous.list {
            self.open(list == List::Tags);
        }
    }

    pub fn reset_scroll(&mut self) -> bool {
        // Search has its own scroll area. Return to the same details when it closes.
        if self.picking() {
            return self.focus;
        }
        !std::mem::replace(&mut self.scrolled, true)
    }

    pub fn picking(&self) -> bool {
        self.list.is_some()
    }

    pub fn close(&mut self) {
        self.list = None;
        self.query.clear();
        self.matches.clear();
        self.focus = false;
    }

    pub fn open(&mut self, tags: bool) {
        self.list = Some(if tags { List::Tags } else { List::Collections });
        self.query.clear();
        self.focus = true;
        self.filter();
    }

    fn filter(&mut self) {
        self.cursor = 0;
        self.matches.clear();
        let Some(list) = self.list else { return };
        let query = self.query.trim().to_lowercase();
        match list {
            List::Tags => {
                let key = tags::normalize_tag(&query).unwrap_or_default();
                self.matches.extend(
                    self.tags
                        .by_use()
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| t.tag.contains(&key))
                        .map(|(i, _)| i),
                );
                self.matches
                    .sort_by_key(|&i| self.tags.by_use().get(i).is_none_or(|t| t.tag != key));
            }
            List::Collections => {
                self.matches.extend(
                    self.folders
                        .rows
                        .iter()
                        .enumerate()
                        .filter(|(_, f)| f.path.to_lowercase().contains(&query))
                        .map(|(i, _)| i),
                );
                self.matches.sort_by_key(|&i| {
                    self.folders.rows.get(i).is_none_or(|f| f.path.to_lowercase() != query)
                });
            }
        }
    }

    fn first_matches(&self) -> bool {
        let Some(&first) = self.matches.first() else { return false };
        match self.list {
            Some(List::Tags) => self
                .tags
                .by_use()
                .get(first)
                .is_some_and(|t| tags::normalize_tag(&self.query).as_ref() == Some(&t.tag)),
            Some(List::Collections) => self
                .folders
                .rows
                .get(first)
                .is_some_and(|f| f.path.to_lowercase() == self.query.trim().to_lowercase()),
            None => false,
        }
    }

    fn create(&self) -> Intent {
        if self.list == Some(List::Tags) {
            Intent::BatchTags(self.query.clone())
        } else {
            Intent::CreateCollection(self.query.trim().to_owned())
        }
    }
}

pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>) {
    egui::Frame::new().inner_margin(Margin::symmetric(16, 0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let session = &mut *stage.session;
        let tags = session.pending_tags.as_deref().unwrap_or(&session.entry.sidecar.tags);
        let org = &mut session.organizer;
        if let Some(list) = org.list {
            picker::show(ui, org, list, tags, stage.intents);
        } else {
            quick(ui, org, tags, stage.intents);
        }
    });
}

fn heading(ui: &mut Ui, label: &str, count: usize, (action, name): (&str, &str)) -> bool {
    let palette = theme::palette(ui.ctx());
    let (row, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), super::HEADING), Sense::hover());
    ui_widgets::within(ui, row, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
            parts::words(ui, label, (TypeRole::Heading.font(), palette.text_strong), f32::INFINITY);
            parts::words(
                ui,
                &count.to_string(),
                (TypeRole::Body.font(), palette.text_secondary),
                f32::INFINITY,
            );
            let button = Button::subtle(action).small().named(name);
            ui.add_space((ui.available_width() - button.width(ui)).max(0.0));
            button.show(ui).clicked()
        })
        .inner
    })
}

fn assigned(ui: &mut Ui, tags: &[String], intents: &mut Vec<Intent>) {
    if tags.is_empty() {
        return;
    }
    ui.add_space(tokens::SPACE_M);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().interact_size.y = tokens::CONTROL_HEIGHT_SMALL;
        ui.spacing_mut().item_spacing = vec2(tokens::SPACE_S, tokens::SPACE_M);
        for tag in tags {
            if chips::tag_chip(ui, tag, chips::TagGround::Panel).remove.clicked() {
                intents.push(Intent::Tag(tag.clone(), false));
            }
        }
    });
}

fn search(ui: &mut Ui, label: &str, key: &str) -> bool {
    ui.add_space(tokens::SPACE_M);
    let palette = theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), tokens::HEAD_CONTROL), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, label));
    let fill = ui_widgets::layout::row::state_fill(ui, &response, palette.panel);
    let edge = egui::Stroke::new(1.0, palette.line_strong);
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, fill, edge, egui::StrokeKind::Inside);
    let mid = rect.center().y;
    let ink = palette.text_secondary;
    ui_widgets::glyph::paint(
        ui,
        icons::MAGNIFYING_GLASS,
        egui::pos2(rect.left() + tokens::SPACE_L, mid),
        tokens::ICON_INLINE,
        ink,
    );
    let left = rect.left() + tokens::SPACE_L * 2.0;
    let width = rect.right() - left - tokens::SPACE_S;
    let line = ui_theme::text::line(ui, label, TypeRole::Body.font(), ink, width);
    let hint = chips::key_hint_width(ui, key, TextWeight::Regular);
    if line.size().x + hint + tokens::SPACE_S <= width {
        chips::paint_key_hint(
            ui,
            key,
            egui::pos2(left + width - hint, mid),
            (false, TextWeight::Regular),
        );
    }
    ui.painter().galley(egui::pos2(left, mid - line.size().y / 2.0), line, ink);
    ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    response
        .on_hover_cursor(egui::CursorIcon::Text)
        .on_hover_text(format!("{label} ({key})"))
        .clicked()
}

fn quick(ui: &mut Ui, org: &mut Organizer, tags: &[String], intents: &mut Vec<Intent>) {
    let all =
        heading(ui, t!("organize.tags"), tags.len(), (t!("organize.all"), t!("organize.all_tags")));
    assigned(ui, tags, intents);
    if search(ui, TAGS.get(), "#") || all {
        org.open(true);
    }
    {
        let mut hints =
            org.tags.suggestions(tags, if tags.len() < tags::MAX_TAGS { 3 } else { 0 }).peekable();
        if hints.peek().is_some() {
            ui.add_space(tokens::SPACE_M);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(tokens::SPACE_S, tokens::SPACE_M);
                ui.spacing_mut().interact_size.y = tokens::CONTROL_HEIGHT_SMALL;
                for tag in hints {
                    if chips::suggestion_chip(ui, tag).clicked() {
                        intents.push(Intent::Tag(tag.to_owned(), true));
                    }
                }
            });
        }
    }
    parts::divider(ui, tokens::SPACE_L + tokens::SPACE_XS, 0.0);
    ui.add_space(tokens::SPACE_M);
    let all = heading(
        ui,
        t!("organize.collections"),
        org.folders.count,
        (t!("organize.all"), t!("organize.all_collections")),
    );
    if search(ui, FOLDERS.get(), "C") || all {
        org.open(false);
    }
    ui.add_space(tokens::SPACE_S);
    for folder in org.folders.rows.iter().take(LIMIT) {
        if let Some(intent) = collections::folder(ui, folder, false) {
            intents.push(intent);
        }
    }
}

pub(in crate::stage) fn reverse(edit: Edit) -> Edit {
    match edit {
        Edit::Add(id) => Edit::Remove(id),
        Edit::Remove(id) => Edit::Add(id),
    }
}

//! The collection rows in the details card. Keep one ordered list for this clip. Build
//! paths and evaluate rules on a changed library snapshot, never per playback frame.

use bsp_i18n::t;
use bsp_model::collection::{ClipFacts, CollectionId, Collections, Edit, suggestions};
use bsp_model::time::WallTime;
use bsp_store::library::ClipEntry;
use egui::{Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, accesskit::Role, pos2, vec2};
use std::sync::Arc;
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};

use super::super::act::Intent;
use super::DETAIL_ROW;

pub(super) struct Folder {
    pub id: CollectionId,
    pub path: String,
    tone: usize,
    pub manual: bool,
    pub automatic: bool,
}

impl Folder {
    pub fn edit(&self) -> Option<Edit> {
        if self.manual {
            Some(Edit::Remove(self.id))
        } else if self.automatic {
            None
        } else {
            Some(Edit::Add(self.id))
        }
    }
}

#[derive(Default)]
pub(super) struct Folders {
    tree: Option<Arc<Collections>>,
    pub rows: Vec<Folder>,
    pub count: usize,
    held: Vec<CollectionId>,
    here: bool,
}

impl Folders {
    pub fn sync(
        &mut self,
        tree: Option<Arc<Collections>>,
        entry: &ClipEntry,
        here: bool,
        now: WallTime,
        changed: bool,
    ) -> bool {
        let Some(tree) = tree else {
            let had_tree = self.tree.is_some();
            *self = Self::default();
            return had_tree;
        };
        let held = &entry.sidecar.collections;
        if !changed
            && self.tree.as_ref().is_some_and(|last| Arc::ptr_eq(last, &tree))
            && *held == self.held
            && here == self.here
        {
            return false;
        }
        let facts = ClipFacts::new(&entry.sidecar, &entry.video_path, here);
        // Folder colours follow the tree, independent of the query and recent use.
        let tones: std::collections::HashMap<_, _> =
            tree.all().iter().enumerate().map(|(index, folder)| (folder.id(), index)).collect();
        let mut rows: Vec<_> = suggestions(&tree, "", tree.len())
            .into_iter()
            .map(|item| {
                let id = item.id();
                let manual = held.contains(&id);
                let automatic =
                    !manual && item.filter().is_some_and(|rule| rule.matches(&facts, now));
                Folder {
                    id,
                    path: tree.path_name(id),
                    manual,
                    automatic,
                    tone: tones.get(&id).copied().unwrap_or_default(),
                }
            })
            .collect();
        // Keep the targets still while ticking several rows. New folders go at the top.
        if self.tree.is_none() {
            rows.sort_by_key(|row| (!row.manual, !row.automatic));
        } else {
            let order: std::collections::HashMap<_, _> =
                self.rows.iter().enumerate().map(|(index, row)| (row.id, index + 1)).collect();
            rows.sort_by_key(|row| order.get(&row.id).copied().unwrap_or_default());
        }
        self.count = rows.iter().filter(|row| row.manual || row.automatic).count();
        self.held.clone_from(held);
        self.here = here;
        self.tree = Some(tree);
        self.rows = rows;
        true
    }
}

pub(super) fn folder(ui: &mut Ui, item: &Folder, active: bool) -> Option<Intent> {
    let automatic = item.automatic;
    if choice(ui, &item.path, item.manual, automatic, active, Some(item.tone)) {
        return item.edit().map(Intent::Membership);
    }
    None
}

/// A single large click target, with the path elided before the trailing check.
pub(super) fn choice(
    ui: &mut Ui,
    name: &str,
    checked: bool,
    auto: bool,
    active: bool,
    folder: Option<usize>,
) -> bool {
    let palette = theme::palette(ui.ctx());
    let sense = if auto { Sense::hover() } else { Sense::click() };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), DETAIL_ROW), sense);
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, !auto, checked || auto, name));
    let base = if active { palette.field } else { egui::Color32::TRANSPARENT };
    let fill = ui_widgets::layout::row::state_fill(ui, &response, base);
    ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, fill);
    let center = rect.center().y;
    let left = rect.left() + tokens::SPACE_L;
    let (icon, ink) = if auto {
        (icons::LIGHTNING, palette.accent)
    } else if let Some(tone) = folder {
        let color = match tone % 3 {
            0 => palette.warning,
            1 => palette.markers.round_won,
            _ => palette.accent,
        };
        (icons::FOLDER_SIMPLE, color)
    } else {
        (icons::TAG, palette.text_secondary)
    };
    ui_widgets::glyph::paint(ui, icon, pos2(left, center), icons::SIZE, ink);
    let right = rect.right() - tokens::SPACE_L;
    let width = if auto { tokens::SPACE_3XL } else { tokens::SPACE_L };
    let label = text::line(
        ui,
        name,
        TypeRole::Control.font(),
        palette.text_primary,
        (right - left - width - tokens::SPACE_L).max(0.0),
    );
    ui.painter().galley(
        pos2(left + tokens::SPACE_L, center - label.size().y / 2.0),
        label,
        palette.text_primary,
    );
    if auto {
        ui.painter().text(
            pos2(rect.right() - tokens::SPACE_XS, center),
            egui::Align2::RIGHT_CENTER,
            t!("organize.auto"),
            TypeRole::Small.font(),
            palette.text_tint,
        );
    } else {
        let mark =
            Rect::from_center_size(pos2(right, center), vec2(tokens::SPACE_L, tokens::SPACE_L));
        if checked {
            ui.painter().rect_filled(mark, tokens::RADIUS_TILE, palette.accent);
            ui_widgets::glyph::paint(
                ui,
                icons::CHECK,
                mark.center(),
                tokens::SPACE_L,
                palette.on_accent,
            );
        } else {
            ui.painter().rect_stroke(
                mark,
                tokens::RADIUS_TILE,
                Stroke::new(1.0, palette.line_strong),
                StrokeKind::Inside,
            );
        }
    }
    ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    let clicked = !auto && response.clicked();
    response.on_hover_ui(|ui| {
        if auto {
            ui.label(t!("organize.auto_tip", collection = name));
        } else {
            ui.label(name);
        }
    });
    clicked
}

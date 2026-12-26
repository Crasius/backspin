//! What the Add-ons page shows under a row the user opened (`super::list`): a table of what the
//! add-on may do, a kind and the add-on's exact rule to a line, the servers it connects to under
//! the rule of the network, then its version with "Open" and "Uninstall". Everything begins on the
//! line the row's name begins on and ends where the row's controls end.

use std::sync::Arc;

use bsp_i18n::{language, t};
use egui::accesskit::Role;
use egui::{Align, Galley, Layout, Pos2, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::panel;

use super::list::{Asked, Shown, kind, unsaid};

/// Between the kinds and their rules.
const COLUMN_GAP: f32 = tokens::SPACE_XL;
/// The most of the width the kinds take.
const KIND_SHARE: f32 = 0.35;
/// Between two permissions.
const RULE_GAP: f32 = tokens::GAP_10;
/// Above and below the table.
const PAD: f32 = tokens::SPACE_S;

/// One line of the table: the kind, its rule and the servers under it.
struct Entry {
    kind: Arc<Galley>,
    rule: Arc<Galley>,
    servers: Vec<Arc<Galley>>,
    /// The line for screen readers.
    said: String,
}

impl Entry {
    fn height(&self) -> f32 {
        let servers = self.servers.iter().map(|server| tokens::SPACE_2XS + server.size().y);
        (self.rule.size().y + servers.sum::<f32>()).max(self.kind.size().y)
    }
}

/// Draws the details of `addon` (module doc) from `left` on; what the user asked.
pub(super) fn show(ui: &mut Ui, addon: &Shown<'_>, left: f32) -> Option<Asked> {
    let right = ui.max_rect().right() - panel::ROW_PAD_X;
    let entries = entries(ui, addon, (right - left).max(0.0));
    let kinds = entries.iter().map(|entry| entry.kind.size().x).fold(0.0, f32::max);
    let table: f32 = entries.iter().map(|entry| entry.height() + RULE_GAP).sum();
    let height = PAD + table + tokens::ROW_CONTROL + 2.0 * PAD;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let mut top = rect.top() + PAD;
    for (index, entry) in entries.iter().enumerate() {
        let band = Rect::from_min_max(pos2(left, top), pos2(right, top + entry.height()));
        let id = ui.scope_id().with(("add-on rule", addon.at, index));
        let response = ui.interact(band, id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &entry.said));
        paint(ui, entry, (band.min, left + kinds + COLUMN_GAP));
        top += entry.height() + RULE_GAP;
    }
    let foot = Rect::from_min_max(
        pos2(left, rect.bottom() - PAD - tokens::ROW_CONTROL),
        pos2(right, rect.bottom() - PAD),
    );
    foot_row(ui, addon, foot)
}

/// The table's lines for `width`.
fn entries(ui: &Ui, addon: &Shown<'_>, width: f32) -> Vec<Entry> {
    let Some(manifest) = addon.manifest else { return Vec::new() };
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Body.font();
    let rules = manifest.rules(language().tag);
    let title =
        |name: &str| text::line(ui, name, font.clone(), palette.text_primary, width * KIND_SHARE);
    let kinds = rules.iter().map(|(permission, _)| title(kind(*permission)).size().x);
    let room = (width - kinds.fold(0.0, f32::max) - COLUMN_GAP).max(0.0);
    let wrapped = |words: &str| {
        let ink = palette.text_secondary;
        text::wrapped(ui, words, (font.clone(), ink), (room, usize::MAX, Align::LEFT))
    };
    rules
        .into_iter()
        .map(|(permission, rule)| {
            let name = kind(permission);
            let rule = rule.unwrap_or_else(|| unsaid(permission, manifest));
            let is_network = permission == bsp_addon::manifest::PermissionKind::Network;
            let servers: Vec<&str> = manifest.hosts.servers().filter(|_| is_network).collect();
            Entry {
                kind: title(name),
                rule: wrapped(rule),
                said: [&[name, rule], servers.as_slice()].concat().join(", "),
                servers: servers.into_iter().map(wrapped).collect(),
            }
        })
        .collect()
}

/// Draws `entry` with its top left at `at` and its rule from `rules` on.
fn paint(ui: &Ui, entry: &Entry, (at, rules): (Pos2, f32)) {
    let palette = theme::palette(ui.ctx());
    ui.painter().galley(at, Arc::clone(&entry.kind), palette.text_primary);
    let mut place = pos2(rules, at.y);
    ui.painter().galley(place, Arc::clone(&entry.rule), palette.text_secondary);
    place.y += entry.rule.size().y;
    for server in &entry.servers {
        place.y += tokens::SPACE_2XS;
        ui.painter().galley(place, Arc::clone(server), palette.text_secondary);
        place.y += server.size().y;
    }
}

/// The version at the left end of `rect` and the buttons at its right end.
fn foot_row(ui: &mut Ui, addon: &Shown<'_>, rect: Rect) -> Option<Asked> {
    let palette = theme::palette(ui.ctx());
    if let Some(manifest) = addon.manifest {
        let version = &manifest.version;
        let about = match manifest.author.trim() {
            "" => t!("addons.version", version),
            author => t!("addons.version_by", version, author),
        };
        let ink = palette.text_secondary;
        let words = text::line(ui, &about, TypeRole::Small.font(), ink, rect.width() / 2.0);
        ui.painter().galley(pos2(rect.left(), rect.center().y - words.size().y / 2.0), words, ink);
    }
    let layout = Layout::right_to_left(Align::Center);
    let mut buttons =
        ui.new_child(UiBuilder::new().id_salt("add-on buttons").max_rect(rect).layout(layout));
    buttons.spacing_mut().item_spacing.x = tokens::SPACE_S;
    let uninstall = Button::secondary(t!("addons.uninstall")).with_icon(icons::TRASH);
    if uninstall.show(&mut buttons).clicked() {
        return Some(Asked::Uninstall(addon.at));
    }
    let opens = addon.has_page && Button::secondary(t!("addons.open")).show(&mut buttons).clicked();
    opens.then_some(Asked::Open(addon.at))
}

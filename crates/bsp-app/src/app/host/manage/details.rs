//! What the Add-ons page shows under a row the user opened (`super::list`): a table of what the
//! add-on may do, a kind and the add-on's exact rule to a line, the servers it connects to under
//! the rule of the network, and below that a line for each other add-on it has to do with
//! (`super::others`), then its version with "Open" and "Uninstall", and for an update the way back to
//! the version that came with Backspin. Everything begins on the line the row's name begins on and
//! ends where the row's controls end.
//!
//! What the setup always installs has no "Uninstall": its switch is the way to be without it.

use std::sync::Arc;

use backspin_contract::link::AddonState;
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Align, Galley, Layout, Pos2, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::panel;

use super::list::{Asked, Shown};
use super::others;
use super::rules::{self, Told};

/// Between the kinds and their rules.
const COLUMN_GAP: f32 = tokens::SPACE_XL;
/// The most of the width the kinds take; a longer one goes on in the next line.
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
    /// Whom "Switch on" at its end is for, by the id and what screen readers call the button.
    switches_on: Option<(String, String)>,
}

impl Entry {
    fn words(&self) -> f32 {
        let servers = self.servers.iter().map(|server| tokens::SPACE_2XS + server.size().y);
        (self.rule.size().y + servers.sum::<f32>()).max(self.kind.size().y)
    }

    fn height(&self) -> f32 {
        let button = if self.switches_on.is_some() { tokens::ROW_CONTROL } else { 0.0 };
        self.words().max(button)
    }
}

/// Draws the details of `shown` (module doc), one of `all`, from `left` on; what the user asked.
pub(super) fn show(
    ui: &mut Ui,
    (shown, all): (&Shown<'_>, &[&AddonState]),
    left: f32,
) -> Option<Asked> {
    let told = [rules::of(shown.addon), others::told(shown.addon, all)].concat();
    let asked = table(ui, (&shown.addon.package.id, &told), left);
    let right = ui.max_rect().right() - panel::ROW_PAD_X;
    let size = vec2(ui.available_width(), tokens::ROW_CONTROL + PAD);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let foot = Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom() - PAD));
    foot_row(ui, shown, foot).or(asked)
}

/// Draws what `addon` may do from `left` on.
pub(super) fn rights(ui: &mut Ui, addon: &AddonState, left: f32) {
    lines(ui, (&addon.package.id, &rules::of(addon)), left);
}

/// Draws what is `told` of the add-on `id` from `left` on, where nothing in it can be clicked.
pub(super) fn lines(ui: &mut Ui, own: (&str, &[Told]), left: f32) {
    let _nobody = table(ui, own, left);
}

/// The table of what is `told` of the add-on `id`, from `left` on; what the user asked in it.
fn table(ui: &mut Ui, (id, told): (&str, &[Told]), left: f32) -> Option<Asked> {
    let right = ui.max_rect().right() - panel::ROW_PAD_X;
    let entries = entries(ui, told, (right - left).max(0.0));
    let kinds = entries.iter().map(|entry| entry.kind.size().x).fold(0.0, f32::max);
    let lines: f32 = entries.iter().map(|entry| entry.height() + RULE_GAP).sum();
    let size = vec2(ui.available_width(), PAD + lines + PAD);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let (mut top, mut asked) = (rect.top() + PAD, None);
    for (index, entry) in entries.iter().enumerate() {
        let band = Rect::from_min_max(pos2(left, top), pos2(right, top + entry.height()));
        let response =
            ui.interact(band, ui.scope_id().with(("add-on rule", id, index)), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &entry.said));
        let words = band.min + vec2(0.0, (entry.height() - entry.words()) / 2.0);
        paint(ui, entry, (words, left + kinds + COLUMN_GAP));
        if let Some((id, name)) = &entry.switches_on {
            let layout = Layout::right_to_left(Align::Center);
            let place = UiBuilder::new().id_salt(("switches on", index)).max_rect(band);
            let button = Button::secondary(t!("others.switch_on")).named(name);
            if button.show(&mut ui.new_child(place.layout(layout))).clicked() {
                asked = Some(Asked::Switch(id.clone(), true));
            }
        }
        top += entry.height() + RULE_GAP;
    }
    asked
}

/// The lines of what is `told` for `width`.
fn entries(ui: &Ui, told: &[Told], width: f32) -> Vec<Entry> {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Body.font();
    let title = |name: &str| {
        let room = (width * KIND_SHARE, usize::MAX, Align::LEFT);
        text::wrapped(ui, name, (font.clone(), palette.text_primary), room)
    };
    let kinds = told.iter().map(|told| title(&told.kind).size().x);
    let room = (width - kinds.fold(0.0, f32::max) - COLUMN_GAP).max(0.0);
    let button = Button::secondary(t!("others.switch_on")).width(ui) + COLUMN_GAP;
    let entry = |told: &Told| {
        let switches_on = told.switches_on.clone();
        let room = if switches_on.is_some() { (room - button).max(0.0) } else { room };
        let wrapped = |words: &str| {
            let ink = palette.text_secondary;
            text::wrapped(ui, words, (font.clone(), ink), (room, usize::MAX, Align::LEFT))
        };
        let servers: Vec<&str> = told.servers.iter().map(String::as_str).collect();
        Entry {
            kind: title(&told.kind),
            rule: wrapped(&told.rule),
            said: [&[told.kind.as_str(), &told.rule], servers.as_slice()].concat().join(", "),
            servers: servers.into_iter().map(wrapped).collect(),
            switches_on: switches_on
                .map(|(id, name)| (id, t!("others.switch_on_named", name = &name))),
        }
    };
    told.iter().map(entry).collect()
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
fn foot_row(ui: &mut Ui, shown: &Shown<'_>, rect: Rect) -> Option<Asked> {
    let palette = theme::palette(ui.ctx());
    let package = &shown.addon.package;
    let version = &package.version;
    if !version.is_empty() {
        let about = match package.author.trim() {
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
    let goes = !shown.addon.is_ours || shown.addon.is_loaded || package.setup.is_storage();
    let uninstall = Button::secondary(t!("addons.uninstall")).with_icon(icons::TRASH);
    if goes && uninstall.show(&mut buttons).clicked() {
        return Some(Asked::Uninstall(package.id.clone()));
    }
    if let Some(before) = &shown.addon.came_with {
        let words = t!("updates.back", version = before.as_str());
        let back = Button::secondary(&words).tooltip(t!("updates.back_tip"));
        if back.show(&mut buttons).clicked() {
            return Some(Asked::GoBack(package.id.clone()));
        }
    }
    let page = shown.page?;
    let opens = Button::secondary(t!("addons.open")).show(&mut buttons).clicked();
    opens.then_some(Asked::Open(page))
}

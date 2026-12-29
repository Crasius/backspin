//! The first start: what an add-on that is on asks a new user ([`Place::FirstStart`]), one page for
//! each, before the library shows. Without one there is no first start, as in every Backspin whose
//! add-ons ask nothing.
//!
//! It stands once, when the host has said what there is, and is over with its last page or "Skip"
//! ([`UiState::setup_seen`]). The title, the content and the buttons keep their places from page to
//! page.
//!
//! [`UiState::setup_seen`]: crate::app::ui_state::UiState::setup_seen

use backspin_contract::link::About;
use backspin_contract::place::Place;
use bsp_i18n::t;
use egui::{Align, Layout, Rect, ScrollArea, Ui, UiBuilder, Vec2, pos2};
use ui_theme::theme::tokens;
use ui_view::Painter;
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::panel;

use super::parts::AppParts;
use crate::app::{App, frame};

const WIDTH: f32 = 560.0;
/// The room beside it.
const SIDE: f32 = tokens::SPACE_XL;
/// Above the title.
const TOP: f32 = 96.0;
const FOOT: f32 = 72.0;

/// The first start while it runs.
#[derive(Default)]
pub struct First {
    /// A new user, and the host did not say yet whether an add-on asks something.
    waits: bool,
    /// The page that shows; `None` while there is none.
    at: Option<usize>,
}

impl First {
    pub fn new(is_first_start: bool) -> Self {
        Self { waits: is_first_start, at: None }
    }

    pub fn is_open(&self) -> bool {
        self.at.is_some()
    }
}

/// Every pass: opens it once the add-ons are known and one of them asks something.
pub fn follow(app: &mut App) {
    if !app.host.first.waits || !app.host.places.is_known() {
        return;
    }
    app.host.first.waits = false;
    if app.host.places.at(&Place::FirstStart, None).is_empty() {
        end(app);
    } else {
        app.host.first.at = Some(0);
    }
}

/// What the user pressed at the foot.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Back,
    On,
    Skip,
}

/// Draws the page the first start is at into `rect`, the whole window.
pub fn show(app: &mut App, ui: &mut Ui, rect: Rect) {
    let Some(at) = app.host.first.at else { return };
    let steps = app.host.places.at(&Place::FirstStart, None);
    let Some(added) = steps.get(at) else {
        // The add-on whose page it was is off.
        end(app);
        return;
    };
    let row = panel::head_row(ui.ctx(), rect.with_max_y(rect.top() + tokens::HEADER_HEIGHT));
    let layout = Layout::left_to_right(Align::Center);
    frame::mark::show(&mut ui.new_child(UiBuilder::new().max_rect(row).layout(layout)));
    let foot = rect.with_min_y(rect.bottom() - FOOT);
    let width = WIDTH.min(rect.width() - 2.0 * SIDE);
    let left = rect.center().x - width / 2.0;
    let column =
        Rect::from_min_max(pos2(left, rect.top() + TOP), pos2(left + width, foot.top() - SIDE));
    let salt = ("first start", at);
    let mut content = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(column));
    content.spacing_mut().item_spacing = Vec2::ZERO;
    let own = &added.contribution.title;
    panel::head_title(&mut content, if own.is_empty() { &added.addon_name } else { own });
    content.add_space(tokens::SPACE_XL);
    let mut parts = AppParts::new(&app.library, &app.pictures);
    let mut painter =
        Painter { places: &app.host.places, pictures: &mut app.pictures, parts: &mut parts };
    let area = ScrollArea::vertical().id_salt(salt).auto_shrink([false, true]);
    area.show(&mut content, |ui| painter.view(ui, added, &About::None));
    let done = parts.done();
    super::parts::run(app, ui.ctx(), done);
    match ways(ui, foot, (at, steps.len())) {
        Some(Way::Back) => app.host.first.at = Some(at - 1),
        Some(Way::On) if at + 1 < steps.len() => app.host.first.at = Some(at + 1),
        Some(Way::On | Way::Skip) => end(app),
        None => return,
    }
    ui.ctx().request_repaint();
}

fn end(app: &mut App) {
    app.host.first.at = None;
    app.ui_state.setup_seen = true;
}

/// The buttons at the foot: the way on in the middle, back at its left and "Skip" at the right.
fn ways(ui: &mut Ui, foot: Rect, (at, pages): (usize, usize)) -> Option<Way> {
    let mut way = None;
    let row = foot.shrink2(egui::vec2(SIDE, tokens::SPACE_L));
    let layout = Layout::right_to_left(Align::Center);
    let mut end = ui.new_child(UiBuilder::new().id_salt("ways").max_rect(row).layout(layout));
    end.spacing_mut().item_spacing.x = tokens::SPACE_S;
    let on = if at + 1 < pages { t!("first.on") } else { t!("first.done") };
    if Button::primary(on).show(&mut end).clicked() {
        way = Some(Way::On);
    }
    if at > 0 && Button::secondary(t!("first.back")).show(&mut end).clicked() {
        way = Some(Way::Back);
    }
    if at + 1 < pages && Button::subtle(t!("first.skip")).show(&mut end).clicked() {
        way = Some(Way::Skip);
    }
    way
}

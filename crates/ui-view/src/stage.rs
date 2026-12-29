//! The app as a painter of views ([`bsp_view::Stage`]): what the core asks for, answered with egui
//! and the app's own widgets.
//!
//! - **A node's floor is a [`Ui`] of its own**, so what egui keeps of it hangs on the node's [`Id`],
//!   and one that cannot be used is disabled as every widget of the app is.
//! - **The memory is egui's**, under the ids of the core turned into egui's ([`eid`]).
//! - **The numbers of the core are the theme's**: this file does not compile when they part.

use std::any::Any;

use backspin_contract::link::About;
use backspin_contract::view::{Kind, Node, Shows, Value};
use bsp_i18n::t;
use bsp_view::{
    Color, Id, Measured, Paint, Reach, Rect, Role, Round, Slide, Stage, Touch, View, Words,
    is_control, look as core,
};
use egui::{
    Color32, Layout, Pos2, Rangef, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder,
    WidgetInfo, accesskit, pos2, vec2,
};
use ui_theme::theme::tokens;
use ui_widgets::controls::splitter::{self, Axis, Bounds};
use ui_widgets::layout::{page, panel, row};

use crate::controls::{self, picker, typed};
use crate::look;
use crate::nodes::{board, card, found, items, sentence, settings, shelf, shows, words};
use crate::painter::{self, Hand};

const fn is(own: f32, theirs: f32) -> bool {
    own.to_bits() == theirs.to_bits()
}

const fn is_round(own: Round, theirs: u8) -> bool {
    is(own.radius(), theirs as f32)
}

const _: () = {
    assert!(is(core::TINY, tokens::SPACE_XS) && is(core::SMALL, tokens::SPACE_S));
    assert!(is(core::MEDIUM, tokens::SPACE_M) && is(core::CARD, tokens::SPACE_L));
    assert!(is(core::LARGE, tokens::HEAD_PAD) && is(core::ROW, tokens::GAP_10));
    assert!(is(core::ICON, tokens::ICON) && is(core::RING, tokens::RING_WIDTH));
    assert!(is(core::CONTROL, tokens::ROW_CONTROL));
    assert!(is(core::LEAST_FIELD, tokens::ROW_STEPPER_WIDTH));
    assert!(is(core::LEAST_TABS, tokens::PANEL_DROPDOWN_WIDTH));
    assert!(is(core::BAR, tokens::PANEL_DROPDOWN_WIDTH));
    assert!(is(core::EMPTY_MARK, tokens::STATE_MARK) && is(core::EMPTY_ICON, tokens::ICON_STATE));
    assert!(is(core::EMPTY_TOP, ui_widgets::feedback::states::TOP_OFFSET));
    assert!(is(core::HALVES, page::COLUMN_GAP) && is(core::HALVES_BELOW, page::LINE_GAP));
    assert!(is(core::TITLE_INSET, panel::GROUP_INSET));
    assert!(is_round(Round::Tile, tokens::RADIUS_TILE));
    assert!(is_round(Round::Small, tokens::RADIUS_SMALL));
    assert!(is_round(Round::Control, tokens::RADIUS_CONTROL));
    assert!(is_round(Round::Medium, tokens::RADIUS_MEDIUM));
    assert!(is_round(Round::Full, tokens::RADIUS_PILL));
};

/// The id egui has for the core's.
pub(crate) fn eid(id: Id) -> egui::Id {
    egui::Id::unique(id)
}

const fn at(own: bsp_view::Pos) -> Pos2 {
    pos2(own.x, own.y)
}

/// A rect of the core as egui's.
pub(crate) const fn rect(own: Rect) -> egui::Rect {
    egui::Rect { min: at(own.min), max: at(own.max) }
}

/// A rect of egui as the core's.
pub(crate) const fn area(own: egui::Rect) -> Rect {
    let egui::Rect { min, max } = own;
    Rect::new(bsp_view::Pos::new(min.x, min.y), bsp_view::Pos::new(max.x, max.y))
}

pub(crate) const fn round(own: Round) -> u8 {
    match own {
        Round::Tile => tokens::RADIUS_TILE,
        Round::Small => tokens::RADIUS_SMALL,
        Round::Control => tokens::RADIUS_CONTROL,
        Round::Medium => tokens::RADIUS_MEDIUM,
        Round::Full => tokens::RADIUS_PILL,
    }
}

pub(crate) const fn role(own: Role) -> accesskit::Role {
    match own {
        Role::Words => accesskit::Role::Label,
        Role::Heading => accesskit::Role::Heading,
        Role::Picture => accesskit::Role::Image,
    }
}

impl<'d> Stage<'d> for Hand<'d, '_> {
    type Floor = Ui;

    fn measure(&mut self, ui: &Ui, own: &Words<'_>, width: f32) -> Measured {
        words::measure(ui, &self.palette, own, width)
    }

    fn own_wide(view: &mut View<'d, Self>, ui: &Ui, node: &'d Node, id: Id) -> f32 {
        match &node.kind {
            Kind::Item { .. } => items::wide(view, ui, node),
            Kind::Setting { .. } => settings::wide(view, ui, node, id),
            Kind::Sentence { .. } => sentence::wide(view, ui, node, id),
            _ => controls::size(ui, node).x,
        }
    }

    fn own_high(view: &mut View<'d, Self>, ui: &Ui, node: &'d Node, id: Id, width: f32) -> f32 {
        match &node.kind {
            Kind::Item { .. } => items::high(view, ui, node, id, width),
            Kind::Picker { .. } => picker::height(ui, node, id),
            Kind::Message { text } => card::message_high(ui, node, text, width),
            Kind::Opener { .. } => tokens::HEAD_CONTROL,
            Kind::Tick { .. } => found::TICK,
            Kind::Tokens { .. } => found::tokens_high(ui, node, width),
            Kind::Finder { .. } => found::finder_high(view, ui, node, id, width),
            Kind::Sentence { .. } => sentence::HEIGHT,
            Kind::Shelf { .. } => shelf::high(view, ui, node, id, width),
            Kind::Clips { clips, in_one_line } => {
                view.stage.painter.parts.clips_height(ui.ctx(), clips, *in_one_line, width)
            }
            Kind::Region { name, subject } => {
                let about = About::Own(subject.clone());
                painter::region_height(view, ui, (name, &about), (width, bsp_view::gap(node)))
            }
            _ => controls::size(ui, node).y,
        }
    }

    fn own(view: &mut View<'d, Self>, ui: &mut Ui, node: &'d Node, id: Id, own: Rect) {
        let own = rect(own);
        match &node.kind {
            Kind::Button { .. }
            | Kind::Link { .. }
            | Kind::Toggle { .. }
            | Kind::Check { .. }
            | Kind::Field { .. }
            | Kind::Secret { .. }
            | Kind::Number { .. }
            | Kind::Rate { .. }
            | Kind::Hour(_)
            | Kind::Flash { .. }
            | Kind::Slider { .. }
            | Kind::Select { .. }
            | Kind::Segments { .. }
            | Kind::Tabs { .. }
            | Kind::Menu { .. }
            | Kind::Chip { .. } => controls::draw(view, ui, node, id),
            Kind::Item { .. } => items::draw(view, ui, node, id, own),
            Kind::Message { text } => card::message(view, ui, node, text),
            Kind::Tick { .. } => found::tick(view, ui, (node, id), own, false),
            Kind::Opener { label, key } => {
                let response = found::opener(view, ui, id, own, (label, key));
                if response.clicked() {
                    controls::clicked(view, ui, node, &response);
                }
            }
            Kind::Board { .. } => board::draw(view, ui, node, id, own),
            Kind::Picker { .. } => picker::draw(view, ui, node, id, own),
            Kind::Tokens { .. } => found::tokens(view, ui, node, id, own),
            Kind::Finder { .. } => found::finder(view, ui, node, id, own),
            Kind::Sentence { .. } => sentence::draw(view, ui, node, id, own),
            Kind::Shelf { .. } => shelf::draw(view, ui, node, id, own),
            Kind::Clips { clips, in_one_line } => ui_widgets::within(ui, own, |ui| {
                view.stage.painter.parts.clips(ui, clips, *in_one_line);
            }),
            Kind::Player(clip) => {
                ui_widgets::within(ui, own, |ui| view.stage.painter.parts.player(ui, *clip));
            }
            Kind::Region { name, subject } => {
                let about = About::Own(subject.clone());
                painter::draw_region(view, ui, (name, &about), bsp_view::gap(node));
            }
            // The core draws these.
            Kind::Nothing
            | Kind::Spacer
            | Kind::Divider
            | Kind::Row
            | Kind::Column
            | Kind::Wrap
            | Kind::Grid { .. }
            | Kind::Table
            | Kind::Stack
            | Kind::Split { .. }
            | Kind::Scroll
            | Kind::Card
            | Kind::Section { .. }
            | Kind::Columns { .. }
            | Kind::Setting { .. }
            | Kind::Figures(_)
            | Kind::Meter { .. }
            | Kind::Level(_)
            | Kind::List { .. }
            | Kind::Text { .. }
            | Kind::ShownCount
            | Kind::Icon(_)
            | Kind::Picture(_)
            | Kind::Stat { .. }
            | Kind::Progress(_)
            | Kind::Skeleton
            | Kind::Empty { .. }
            | Kind::Qr(_)
            | Kind::Drawing(_) => {}
        }
    }

    fn settings_high(
        view: &mut View<'d, Self>,
        ui: &Ui,
        rows: &[(&'d Node, Id)],
        width: f32,
    ) -> f32 {
        settings::high(view, ui, rows, width)
    }

    fn settings(view: &mut View<'d, Self>, ui: &mut Ui, rows: &[(&'d Node, Id)], own: Rect) {
        settings::draw(view, ui, rows, rect(own));
    }

    fn paint(&mut self, ui: &mut Ui, what: Paint<'_>) {
        let color = |own: Color| look::color(own, &self.palette);
        match what {
            Paint::Plate { rect: own, round: corners, fill, of, edge } => {
                let touched = of.and_then(|id| ui.ctx().read_response(eid(id)));
                let ground = color(fill);
                let fill = touched.map_or(ground, |own| row::state_fill(ui, &own, ground));
                let edge = edge.map_or(Stroke::NONE, |(width, ink)| Stroke::new(width, color(ink)));
                if fill != Color32::TRANSPARENT || edge != Stroke::NONE {
                    ui.painter().rect(rect(own), round(corners), fill, edge, StrokeKind::Inside);
                }
            }
            Paint::Line { from, to, color: ink } => {
                ui.painter().hline(from.x..=to.x, from.y, Stroke::new(1.0, color(ink)));
            }
            Paint::Disc { center, radius, color: ink } => {
                ui.painter().circle_filled(at(center), radius, color(ink));
            }
            Paint::Words { words: own, rect: room, is_centred, said } => {
                words::paint(ui, &self.palette, &own, (room, is_centred, said));
            }
            Paint::Title { text, rect: own } => {
                // The app's title stands in from the edge of its room.
                let room = own.with_left(own.min.x - core::TITLE_INSET);
                ui_widgets::within(ui, rect(room), |ui| panel::group_title(ui, text));
            }
            Paint::Icon { icon, center, side, color: ink, may_be_sign } => {
                words::icon(ui, &self.palette, (icon, may_be_sign), (at(center), side), ink);
            }
            Paint::Picture { picture, rect: own, round: corners, name } => {
                let own = (rect(own), round(corners));
                words::picture(self, ui, picture, own, name);
            }
            Paint::Drawing { drawing, rect: own } => {
                let mut ink = crate::drawing::Ink {
                    palette: &self.palette,
                    addon: &self.added.addon,
                    pictures: &mut *self.painter.pictures,
                };
                crate::drawing::paint(ui.painter(), rect(own), drawing, &mut ink);
            }
            Paint::Chip { text, icon, tone, rect: own, is_marked } => {
                words::chip(text, icon, tone).show(ui);
                if is_marked {
                    let edge = Stroke::new(1.0, self.palette.edge_strong);
                    let radius = tokens::RADIUS_PILL;
                    ui.painter().rect_stroke(rect(own), radius, edge, StrokeKind::Inside);
                }
            }
            Paint::Bar { part, rect: own, name } => {
                let name = if name.is_empty() { t!("progress") } else { name };
                let own = rect(own);
                ui_widgets::within(ui, own, |ui| {
                    ui_widgets::controls::slider::progress_bar(ui, part, own.width(), name)
                });
            }
            Paint::Skeleton { rect: own, round: corners } => {
                shows::skeleton(self, ui, rect(own), round(corners));
            }
            Paint::Code { data, rect: own, id, name } => {
                shows::code(ui, (id, name), data, rect(own));
            }
        }
    }

    fn inside(
        view: &mut View<'d, Self>,
        ui: &mut Ui,
        node: &'d Node,
        id: Id,
        own: Rect,
        then: impl FnOnce(&mut View<'d, Self>, &mut Ui),
    ) {
        // A control stands where every widget of a row does.
        let layout = if is_control(node) {
            Layout::left_to_right(egui::Align::Center)
        } else {
            Layout::top_down(egui::Align::Min)
        };
        let builder = UiBuilder::new().scope_id(eid(id)).max_rect(rect(own)).layout(layout);
        let mut ui = ui.new_child(builder);
        if node.look.disabled_because.is_some() {
            ui.disable();
        }
        then(view, &mut ui);
    }

    fn cut(
        view: &mut View<'d, Self>,
        ui: &mut Ui,
        own: Rect,
        then: impl FnOnce(&mut View<'d, Self>, &mut Ui),
    ) {
        ui.scope(|ui| {
            ui.shrink_clip_rect(rect(own));
            then(view, ui);
        });
    }

    fn scroll(
        view: &mut View<'d, Self>,
        ui: &mut Ui,
        _: Id,
        _: Rect,
        high: impl FnOnce(&mut View<'d, Self>, &Ui, f32) -> f32,
        draw: impl FnOnce(&mut View<'d, Self>, &mut Ui, Rect),
    ) {
        // The floor is the node's own: its id and its room are.
        ScrollArea::vertical().id_salt("scroll").auto_shrink(false).show(ui, |ui| {
            let width = (ui.available_width() - tokens::SCROLL_GUTTER).max(0.0);
            let height = high(view, ui, width);
            let (own, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            draw(view, ui, area(own));
        });
    }

    fn seen(&self, ui: &Ui) -> Rect {
        area(ui.clip_rect())
    }

    fn touch(&mut self, ui: &mut Ui, reach: Reach<'d>) -> Touch {
        let look = &reach.node.look;
        let is_pressed = reach.is_clickable || !look.menu.is_empty();
        let sense = if is_pressed { Sense::click() } else { Sense::hover() };
        let sense = if look.drags.is_some() { sense | Sense::drag() } else { sense };
        let response = ui.interact(rect(reach.rect), eid(reach.id), sense);
        if reach.is_clickable {
            response.widget_info(|| {
                let (role, is_on) = (accesskit::Role::Button, response.enabled());
                WidgetInfo::selected(role, is_on, reach.is_selected, reach.name())
            });
        }
        let touch = Touch {
            is_hovered: response.hovered(),
            is_clicked: response.clicked(),
            is_double_clicked: response.double_clicked(),
        };
        controls::attend(self, ui, reach.node, response, false);
        touch
    }

    fn slide(&mut self, ui: &mut Ui, _: Id, slide: Slide) -> f32 {
        let range = Rangef::new(slide.least, slide.most);
        let bounds = Bounds { range, default: slide.usual };
        let mut width = slide.width;
        ui_widgets::within(ui, rect(slide.rect), |ui| {
            splitter::splitter(ui, &mut width, bounds, Axis::Vertical, t!("split.name"))
        });
        if (width - slide.width).abs() > f32::EPSILON {
            ui.ctx().request_repaint();
        }
        width
    }

    fn came(&mut self, ui: &Ui, id: Id) -> Option<bool> {
        // What the app kept from an earlier run says nothing yet: the user has come with the first
        // answer.
        if !self.painter.places.hears(self.added, self.about) {
            return None;
        }
        let (at, pass) = (eid(id.with("arrived")), ui.ctx().cumulative_pass_nr());
        let has_pointer = ui.input(|input| input.pointer.has_pointer());
        let before = ui.data(|data| data.get_temp::<(u64, bool)>(at));
        ui.data_mut(|data| data.insert_temp(at, (pass, has_pointer)));
        match before.filter(|(last, _)| last + 1 >= pass) {
            None => Some(true),
            Some((_, false)) if has_pointer => Some(false),
            Some(_) => None,
        }
    }

    fn says(&mut self, ui: &mut Ui, own: Rect, as_what: Role, words: &str) {
        words::name(ui, rect(own), role(as_what), words);
    }

    fn recall<T: Any + Clone + Send + Sync>(&self, ui: &Ui, id: Id) -> Option<T> {
        ui.data(|data| data.get_temp(eid(id)))
    }

    fn keep<T: Any + Clone + Send + Sync>(&mut self, ui: &Ui, id: Id, value: Option<T>) {
        ui.data_mut(|data| match value {
            Some(value) => {
                data.insert_temp(eid(id), value);
            }
            None => data.remove::<T>(eid(id)),
        });
    }

    fn send(&mut self, action: u32, value: Value) {
        self.painter.places.act(self.added, self.about, action, value);
    }

    fn keep_typed(&mut self, ui: &Ui, secrets: &[String]) {
        typed::keep(self, ui.ctx(), secrets);
    }

    fn opens_under(&mut self, id: Id, own: Rect) {
        self.painter.places.picked_at(rect(own), Some(eid(id)));
    }

    fn show(&mut self, shows: &Shows) {
        self.painter.parts.show_on_wall(&self.added.addon, shows);
    }

    fn is_shown(&self, shows: &Shows) -> bool {
        self.painter.parts.on_wall(&self.added.addon).as_ref() == Some(&shows.key)
    }

    fn shown_count(&self) -> String {
        self.painter.parts.shown_count()
    }
}

//! The app as a painter of views ([`bsp_view::Stage`]): what the core asks for, answered with egui
//! and the app's own widgets.
//!
//! - **A node's floor is a [`Ui`] of its own**, so what egui keeps of it hangs on the node's [`Id`],
//!   and one that cannot be used is disabled as every widget of the app is.
//! - **The memory is egui's**, under the ids of the core turned into egui's ([`eid`]).
//! - **The numbers of the core are the theme's**: this file does not compile when they part.

pub(crate) mod floating;
pub(crate) mod group;
pub(crate) mod hands;
pub(crate) mod lifted;
pub(crate) mod scrolling;
pub(crate) mod surface;

use std::any::Any;
use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::drawing;
use backspin_contract::link::Cause;
use backspin_contract::view::{Cursor, Keys, Kind, Node, Played, PlayerNow, Shows, Steer, Value};
use bsp_i18n::t;
use bsp_view::{
    Carried, Color, Event, Floating, Group, Id, Measured, Paint, Pos, Reach, Rect, Rgba, Role,
    Round, Scrolled, Slide, Stage, Touch, View, Words, World, is_control, look as core,
};
use egui::{
    Color32, CornerRadius, DragAndDrop, Layout, Pos2, Rangef, Stroke, StrokeKind, Ui, UiBuilder,
    accesskit, pos2,
};
use ui_theme::theme::motion;
use ui_theme::theme::tokens;
use ui_widgets::controls::splitter::{self, Axis, Bounds};
use ui_widgets::keeps;
use ui_widgets::layout::{page, panel, row, stage as frame};

use crate::areas::region;
use crate::controls::{self, picker, typed};
use crate::look;
use crate::nodes::{
    board, card, clips, found, items, player, sentence, settings, shelf, shows, words,
};
use crate::painter::Hand;
use crate::places::Around;
use crate::sheet::cards;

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
    assert!(is(core::SURFACE, tokens::viewer::CARD_PAD));
    assert!(core::SURFACE_CORNER == tokens::viewer::CARD_RADIUS);
    assert!(is(core::PLAY_BUTTON, tokens::BAR_CONTROL));
};

/// The id egui has for the core's.
pub(crate) fn eid(id: Id) -> egui::Id {
    egui::Id::unique(id)
}

pub(crate) const fn at(own: bsp_view::Pos) -> Pos2 {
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

pub(crate) const fn round(own: Round) -> CornerRadius {
    match own {
        Round::None => CornerRadius::ZERO,
        Round::Tile => CornerRadius::same(tokens::RADIUS_TILE),
        Round::Small => CornerRadius::same(tokens::RADIUS_SMALL),
        Round::Control => CornerRadius::same(tokens::RADIUS_CONTROL),
        Round::Medium => CornerRadius::same(tokens::RADIUS_MEDIUM),
        Round::Full => CornerRadius::same(tokens::RADIUS_PILL),
        Round::Own([nw, ne, se, sw]) => CornerRadius { nw, ne, sw, se },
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

    fn pieces(
        &mut self,
        ui: &Ui,
        own: &Words<'_>,
        room: Rect,
        is_centred: bool,
    ) -> Vec<(usize, Rect)> {
        words::pieces(ui, &self.palette, own, (room, is_centred))
    }

    fn own_wide(view: &mut View<'d, Self>, ui: &Ui, node: &'d Node, id: Id) -> f32 {
        match &node.kind {
            Kind::Item { .. } => items::wide(view, ui, node),
            Kind::Setting { .. } => settings::wide(view, ui, node, id),
            Kind::Sentence { .. } => sentence::wide(view, ui, node, id),
            Kind::Region { .. } | Kind::Original | Kind::Added | Kind::Guest(_) => {
                region::wide(view, ui, node, id)
            }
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
            Kind::Surface => cards::high(view, ui, (node, id), width),
            Kind::Clips { clips: all, in_one_line } => {
                clips::high(&view.stage, all, *in_one_line, width)
            }
            Kind::Region { .. } | Kind::Original | Kind::Added | Kind::Guest(_) => {
                region::high(view, ui, (node, id), width)
            }
            _ => controls::size(ui, node).y,
        }
    }

    fn own_gives_way(view: &mut View<'d, Self>, ui: &Ui, node: &'d Node) -> bool {
        if !matches!(node.kind, Kind::Item { .. }) {
            return region::fills(view, ui, node);
        }
        let id = view.stage.id_in_view(node);
        !items::is_folded(view, ui, node, id)
            && node.children.iter().any(|own| view.gives_way(ui, own))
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
            Kind::Clips { clips: all, in_one_line } => {
                clips::draw(&mut view.stage, ui, (all, *in_one_line), (id, own));
            }
            Kind::Player { clip, key, part } => {
                player::draw(view, ui, (*clip, key, *part), (id, own));
            }
            Kind::Surface => cards::draw(view, ui, (node, id), own),
            Kind::Region { .. } | Kind::Original | Kind::Added | Kind::Guest(_) => {
                region::draw(view, ui, (node, id), own);
            }
            // The core draws these.
            Kind::Nothing
            | Kind::Newer
            | Kind::Spacer
            | Kind::Divider
            | Kind::Row
            | Kind::Column
            | Kind::Sheet(_)
            | Kind::Wrap
            | Kind::Grid { .. }
            | Kind::Table
            | Kind::Stack
            | Kind::Split { .. }
            | Kind::Scroll
            | Kind::Card
            | Kind::Section { .. }
            | Kind::Titled { .. }
            | Kind::Arranged(_)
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
            Paint::Card { rect: own } => frame::ground(ui, rect(own)),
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
            Paint::Shapes { shapes, frame, ink } => {
                let mut ink = crate::drawing::Ink {
                    palette: &self.palette,
                    words: look::rgba(ink),
                    addon: &self.added.addon,
                    pictures: &mut *self.painter.pictures,
                };
                crate::drawing::shapes(ui.painter(), frame, shapes, &mut ink);
            }
            Paint::Surface(own) => surface::paint(self, ui, own),
            Paint::Felt { rect: own, corners, of, is_felt } => {
                if let Some(response) = ui.ctx().read_response(eid(of)) {
                    surface::felt(ui, &self.palette, &response, (rect(own), corners, is_felt));
                }
            }
            Paint::Chip { text, icon, tone, rect: own, is_marked } => {
                words::chip(text, icon, tone).show(ui);
                if is_marked {
                    let edge = Stroke::new(1.0, self.palette.edge_strong);
                    let radius = tokens::RADIUS_PILL;
                    ui.painter().rect_stroke(rect(own), radius, edge, StrokeKind::Inside);
                }
            }
            Paint::Bar { part, rect: own, name, color } => {
                let name = if name.is_empty() { t!("progress") } else { name };
                shows::bar(ui, (part, rect(own)), name, color.map(look::rgba));
            }
            Paint::Skeleton { rect: own, round: corners } => {
                shows::skeleton(self, ui, rect(own), round(corners));
            }
            Paint::Code { data, rect: own, id, name } => {
                shows::code(ui, (id, name), data, rect(own));
            }
        }
    }

    fn tint(&self, own: Color) -> Rgba {
        look::seen(look::color(own, &self.palette))
    }

    fn color(&self, own: drawing::Color) -> Rgba {
        look::seen(look::drawn(own, &self.palette, self.palette.text_primary))
    }

    fn group(
        view: &mut View<'d, Self>,
        ui: &mut Ui,
        own: &Group,
        then: impl FnOnce(&mut View<'d, Self>, &mut Ui),
    ) {
        group::draw(ui, own, |ui| then(view, ui));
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
        // The app's own line of a list stays where it is: its words are under the pointer.
        let is_line = matches!(node.kind, Kind::Item { .. });
        if !is_line && view.is_carried(node) {
            lifted::draw(&mut ui, rect(own), &node.look, |ui| then(view, ui));
        } else {
            then(view, &mut ui);
        }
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
        own: Scrolled<'_>,
        long: impl FnOnce(&mut View<'d, Self>, &Ui, f32) -> f32,
        draw: impl FnOnce(&mut View<'d, Self>, &mut Ui, Rect),
    ) {
        let view = std::cell::RefCell::new(view);
        // The floor is the node's own: its id and its room are.
        scrolling::show(
            ui,
            own,
            |ui, width| long(&mut view.borrow_mut(), ui, width),
            |ui, whole| draw(&mut view.borrow_mut(), ui, area(whole)),
        );
    }

    fn seen(&self, ui: &Ui) -> Rect {
        area(ui.clip_rect())
    }

    fn window(&self, ui: &Ui) -> Rect {
        area(ui.ctx().content_rect())
    }

    fn above(
        view: &mut View<'d, Self>,
        ui: &mut Ui,
        own: Floating,
        then: impl FnOnce(&mut View<'d, Self>, &mut Ui),
    ) {
        let palette = view.stage.palette;
        floating::show(ui, &palette, own, |ui| then(view, ui));
    }

    fn closes(&mut self, ui: &Ui, own: Floating) -> bool {
        floating::closes(ui, own)
    }

    fn touch(&mut self, ui: &mut Ui, reach: &Reach<'d>) -> Touch {
        let id = self.known(reach.id);
        let response = hands::touch(ui, reach, id);
        controls::attend(self, ui, (reach.look, reach.hint), response.clone(), false);
        Touch {
            is_hovered: response.hovered(),
            is_clicked: response.clicked(),
            is_double_clicked: response.double_clicked(),
            is_asked: hands::is_asked(ui, id),
        }
    }

    fn carried(&self, ui: &Ui) -> Option<Arc<Carried>> {
        let own = DragAndDrop::payload::<Carried>(ui.ctx())?;
        own.is_of(&self.added.addon).then_some(own)
    }

    fn events(&mut self, ui: &Ui) -> Vec<Event> {
        hands::events(ui)
    }

    fn pointer(&self, ui: &Ui) -> Option<Pos> {
        hands::pointer(ui)
    }

    fn is_free(&self, ui: &Ui, at: Pos) -> bool {
        hands::is_free(ui, at)
    }

    fn keys(&self, ui: &Ui) -> Keys {
        ui.input(|input| hands::held(input.modifiers))
    }

    fn key(&mut self, ui: &Ui, key: &str, takes: &dyn Fn(Keys) -> bool) -> Option<Keys> {
        hands::key(ui, key, takes)
    }

    fn keeps(&mut self, ui: &Ui, key: &str, takes: &dyn Fn(Keys) -> bool) {
        if let Some(key) = egui::Key::from_name(key) {
            keeps::keep(ui.ctx(), key, |held| takes(hands::held(held)));
        }
    }

    fn is_page(&self) -> bool {
        self.is_page
    }

    fn page_hears(&self, ui: &Ui, key: &str) -> bool {
        !self.is_resting() && hands::page_hears(ui, key)
    }

    fn focus(&self, ui: &Ui) -> Option<(Rect, bool)> {
        hands::focused(ui).map(|(own, is_seen)| (area(own), is_seen))
    }

    fn has_focus(&self, ui: &Ui, id: Id) -> bool {
        hands::has_focus(ui.ctx(), self.known(id))
    }

    fn focus_on(&mut self, ui: &Ui, id: Id) {
        hands::focus_on(ui.ctx(), self.known(id));
    }

    fn cursor(&mut self, ui: &Ui, own: Cursor) {
        ui.ctx().set_cursor_icon(hands::cursor(own));
    }

    fn scroll_to(&mut self, ui: &mut Ui, own: Rect) {
        ui.scroll_to_rect(rect(own), None);
    }

    fn slide(&mut self, ui: &mut Ui, _: Id, slide: Slide) -> f32 {
        let range = Rangef::new(slide.least, slide.most);
        let bounds = Bounds { range, default: slide.usual };
        let mut first = slide.first;
        let axis = if slide.is_down { Axis::Horizontal } else { Axis::Vertical };
        ui_widgets::within(ui, rect(slide.rect), |ui| {
            splitter::splitter(ui, &mut first, bounds, axis, t!("split.name"))
        });
        if (first - slide.first).abs() > f32::EPSILON {
            ui.ctx().request_repaint();
        }
        first
    }

    fn came(&mut self, ui: &Ui, id: Id) -> Option<bool> {
        // What the app kept from an earlier run says nothing yet: the user has come with the first
        // answer.
        if !self.is_heard() {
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

    fn world(&self, ui: &Ui) -> World {
        let ctx = ui.ctx();
        let (now, is_front) = ctx.input(|input| (input.time, input.focused));
        let Around { game_runs, is_host_gone } = self.painter.places.around();
        World {
            now,
            place: self.place,
            is_light: !self.palette.is_dark,
            is_still: !motion::is_on(ctx),
            is_behind: !is_front,
            game_runs,
            is_host_gone,
        }
    }

    fn again(&mut self, ui: &Ui, seconds: f64) {
        if seconds > 0.0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(seconds));
        } else {
            ui.ctx().request_repaint();
        }
    }

    fn number(&self, own: f64, digits: u8) -> String {
        bsp_i18n::decimal(own, usize::from(digits))
    }

    fn point(&self) -> char {
        bsp_i18n::language().decimal
    }

    fn send(&mut self, action: u32, value: Value, cause: Cause) {
        // It is about the clip before.
        if self.is_resting() {
            return;
        }
        self.painter.places.act_by(cause, (self.added, self.about), action, value);
    }

    fn keep_typed(&mut self, ui: &Ui, secrets: &[String]) {
        typed::keep(self, ui.ctx(), secrets);
    }

    fn opens_under(&mut self, id: Id, own: Rect) {
        self.painter.places.picked_at(rect(own), Some(self.known(id)));
    }

    fn show(&mut self, shows: &Shows) {
        if self.is_resting() {
            return;
        }
        self.painter.parts.show_on_wall(&self.added.addon, shows);
    }

    fn is_shown(&self, shows: &Shows) -> bool {
        self.painter.parts.on_wall(&self.added.addon).as_ref() == Some(&shows.key)
    }

    fn is_picked(&self, clip: ClipId) -> bool {
        self.painter.parts.is_picked(clip)
    }

    fn player(&mut self, key: &str, own: &Played) -> Option<PlayerNow> {
        let whose = self.whose(key, own);
        self.painter.players.as_mut()?.now(whose)
    }

    fn steers(&mut self, key: &str, own: &Played, to: Steer) {
        let whose = self.whose(key, own);
        if let Some(players) = self.players_of_now() {
            players.steer(whose, to);
        }
    }

    fn watches(&mut self, key: &str, own: &Played, at: Vec<f64>) {
        let whose = self.whose(key, own);
        if let Some(players) = &mut self.painter.players {
            players.watches(whose, at);
        }
    }

    fn shown_count(&self) -> String {
        self.painter.parts.shown_count()
    }
}

//! The window: the views on the left, the one that is chosen in the middle, what a hand sends and
//! how long a save took at the foot, and the inspector on the right while it is asked for.
//!
//! Nothing that is shown goes away while a save is built. A build that fails lays its words over the
//! last view that was good.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use backspin_contract::op::SheetKind;
use backspin_contract::view::{Node, Value};
use bsp_model::settings::Theme;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_view::Drawn;
use egui::accesskit::Role;
use egui::{
    Context, Event, Key, Modifiers, Rangef, Rect, Sense, Stroke, Ui, UiBuilder, Vec2, WidgetInfo,
    pos2, vec2,
};
use ui_theme::theme::{self, icons, tokens, tokens::TypeRole};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::splitter::{self, Axis, Bounds};
use ui_widgets::controls::tabs::{self, Segments};
use ui_widgets::elide;
use ui_widgets::layout::panel;

use super::board::{self, Board};
use super::list::{self, Chosen};
use super::told::{Told, told};
use super::work::{News, Of};
use super::{gallery, inspector};
use crate::shot::{Pose, View, guests};
use crate::stand::{Author, Guest, Stand, around};

/// The widths of the app's places, and all the room there is.
const WIDTHS: [(&str, Option<f32>); 4] =
    [("380", Some(380.0)), ("620", Some(620.0)), ("1100", Some(1100.0)), ("Fill", None)];
const NARROWEST: f32 = 200.0;
const WIDEST: f32 = 2400.0;
/// Between the edge of the middle and a view.
const AROUND: f32 = tokens::SPACE_XL;

/// The views of one add-on, or the building blocks of the SDK.
pub(super) struct Group {
    pub author: Author,
    pub views: Vec<View>,
    /// Whether its tests have run.
    pub is_ready: bool,
    trouble: Option<String>,
}

/// The view that is open.
struct Open {
    chosen: Chosen,
    stand: Stand,
    /// Its own code, for a building block.
    answers: Option<gallery::Open>,
    /// What it shows now: what a hand sends is found in it.
    node: Node,
    pose: Pose,
    /// The room its test gave it, until a width is chosen.
    size: Option<Vec2>,
    board: Option<Board>,
}

/// What the inspector holds: the node a click was on.
type Held = (String, bsp_view::Id);

#[expect(clippy::struct_excessive_bools, reason = "each is a switch of its own")]
pub(super) struct Desk {
    groups: Vec<Group>,
    chosen: Option<Chosen>,
    open: Option<Open>,
    is_light: bool,
    width: Option<f32>,
    shows_states: bool,
    inspects: bool,
    held: Option<Held>,
    said: Option<Told>,
    is_building: bool,
    /// When what is about to be drawn was saved, and how long the last one took.
    saved: Option<Timestamp>,
    took: Option<TimeSpan>,
    news: Receiver<News>,
    clock: Arc<dyn Clock>,
}

impl Desk {
    /// `pictures` is the folder of the gallery, where it is there.
    pub fn new(
        authors: Vec<Author>,
        pictures: Option<PathBuf>,
        news: Receiver<News>,
        clock: Arc<dyn Clock>,
        is_light: bool,
    ) -> Self {
        let of = |author| Group { author, views: Vec::new(), is_ready: false, trouble: None };
        let mut groups: Vec<Group> = authors.into_iter().map(of).collect();
        let (id, folder) = (gallery::ID.to_owned(), pictures.unwrap_or_default());
        let author = Author { id, name: "Gallery".into(), folder };
        groups.push(Group { views: gallery::views(), is_ready: true, ..of(author) });
        // Whoever has no add-on here came for the gallery.
        let is_alone = groups.len() == 1;
        let mut own = Self {
            groups,
            chosen: None,
            open: None,
            is_light,
            width: None,
            shows_states: false,
            inspects: false,
            held: None,
            said: None,
            is_building: false,
            saved: None,
            took: None,
            news,
            clock,
        };
        if is_alone {
            own.choose_first(0);
        }
        own
    }

    fn choose_first(&mut self, group: usize) {
        let first = self.groups.get(group).and_then(|own| own.views.first());
        self.chosen = first.map(|own| Chosen { group, name: own.name.clone() });
    }

    /// Takes what the other thread said.
    fn listen(&mut self) {
        while let Ok(news) = self.news.try_recv() {
            match news {
                News::Builds => self.is_building = true,
                News::Rests => self.is_building = false,
                News::Built { of, views, trouble, saved } => {
                    let group = match of {
                        Of::Addon(at) => at,
                        Of::Gallery => self.groups.len() - 1,
                    };
                    self.takes(group, views, trouble);
                    self.saved = saved.or(self.saved);
                }
            }
        }
    }

    fn takes(&mut self, group: usize, views: Vec<View>, trouble: Option<String>) {
        let Some(own) = self.groups.get_mut(group) else { return };
        own.is_ready = true;
        if trouble.is_none() {
            own.views = views;
        } else {
            // Those that did not come this time stay as they were.
            for view in views {
                match own.views.iter_mut().find(|own| own.name == view.name) {
                    Some(own) => *own = view,
                    None => own.views.push(view),
                }
            }
        }
        own.trouble = trouble;
        if let Some(open) = self.open.as_mut().filter(|open| open.chosen.group == group) {
            // Its own code is that of before the save.
            (open.answers, open.board) = (None, None);
            match own.views.iter().find(|own| own.name == open.chosen.name) {
                Some(view) if view.pose == open.pose => {
                    open.node = view.node.clone();
                    open.stand.answers(&view.node);
                }
                // The test does something else to it now: it is opened anew.
                Some(_) => self.open = None,
                None => {}
            }
        }
        // What this add-on has in the view of another one is new as well.
        let guests = self.guests();
        if let Some(open) = &mut self.open {
            open.stand.stands_with(&guests);
            open.board = None;
        }
        if self.chosen.is_none() {
            self.choose_first(group);
        }
    }

    /// What the add-ons have in each other's regions; the gallery has nothing there.
    fn guests(&self) -> Vec<Guest> {
        let addons = self.groups.split_last().map_or(&[][..], |own| own.1);
        guests(addons.iter().map(|own| (&own.author, &own.views[..])))
    }

    fn view(&self, chosen: &Chosen) -> Option<(&Author, &View)> {
        let group = self.groups.get(chosen.group)?;
        Some((&group.author, group.views.iter().find(|own| own.name == chosen.name)?))
    }

    /// Opens what is chosen, unless it is.
    fn opens(&mut self) {
        let is_open = self.open.as_ref().map(|own| &own.chosen) == self.chosen.as_ref();
        if is_open {
            return;
        }
        let of = |chosen: &Chosen| {
            let (author, view) = self.view(chosen)?;
            let is_block = chosen.group + 1 == self.groups.len();
            let mut node = view.node.clone();
            let mut answers = None;
            if is_block {
                let (own, shown) = gallery::Open::of(&view.name);
                // One of a newer gallery than this program's has nobody to answer for it.
                if shown == node {
                    (answers, node) = (Some(own), shown);
                }
            }
            let pose = view.pose.clone();
            let mut stand = Stand::new(author, (&view.own, &node), pose.forced());
            stand.stands_with(&self.guests());
            // A dialog would stand in the middle of this window: its parts are enough here.
            stand.stands_over(pose.sheet.filter(|kind| *kind == SheetKind::Stage));
            let size = pose.size.map(|own| own + around(&view.own.place));
            Some(Open { chosen: chosen.clone(), stand, answers, node, pose, size, board: None })
        };
        let open = self.chosen.as_ref().and_then(of);
        self.open = open;
        (self.held, self.said) = (None, None);
    }

    /// How wide a view is; `None` for all the room there is.
    fn width(&self) -> Option<f32> {
        let given = self.open.as_ref().and_then(|own| own.size);
        given.map(|own| own.x).or(self.width)
    }

    fn choose_width(&mut self, width: Option<f32>) {
        self.width = width;
        if let Some(open) = &mut self.open {
            open.size = None;
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.listen();
        self.opens();
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F12)) {
            self.inspects = !self.inspects;
            self.held = None;
        }
        let palette = theme::palette(ui.ctx());
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0, palette.frame);
        let left = all.with_max_x(all.left() + tokens::SIDEBAR_WIDTH);
        let rest = all.with_min_x(left.right());
        ui.painter().rect_filled(left, 0, palette.panel);
        let line = Stroke::new(1.0, palette.line);
        ui.painter().vline(left.right(), all.y_range(), line);
        let picked =
            ui_widgets::within(ui, left, |ui| list::list(ui, &self.groups, self.chosen.as_ref()));
        if let Some(picked) = picked {
            self.chosen = Some(picked);
            self.opens();
        }
        let head = rest.with_max_y(rest.top() + tokens::HEADER_HEIGHT);
        panel::page_head_in(ui, head, |ui| self.head(ui));
        let foot = rest.with_min_y(rest.bottom() - tokens::LIST_ROW);
        let mut middle = Rect::from_min_max(head.left_bottom(), foot.right_top());
        let mut drawn = Vec::new();
        let beside = middle.with_min_x(middle.right() - inspector::WIDTH);
        if self.inspects {
            middle = middle.with_max_x(beside.left());
        }
        ui_widgets::within(ui, middle, |ui| {
            ui.shrink_clip_rect(middle);
            drawn = self.middle(ui);
        });
        if self.inspects {
            ui.painter().vline(beside.left(), beside.y_range(), line);
            let own = self.pointed(ui, &drawn, middle);
            ui_widgets::within(ui, beside, |ui| inspector::show(ui, own.as_ref()));
        }
        self.trouble(ui, middle);
        self.hears(ui.ctx());
        ui.painter().hline(foot.x_range(), foot.top(), line);
        ui_widgets::within(ui, foot, |ui| self.foot(ui));
    }

    fn head(&mut self, ui: &mut Ui) {
        // What stands at the end takes its room first, and the name what is left.
        let room = ui.max_rect();
        let mut right = room.right();
        let mut from_right = |ui: &mut Ui, width: f32, show: &mut dyn FnMut(&mut Ui)| {
            let rect = Rect::from_x_y_ranges(right - width..=right, room.y_range());
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            show(&mut ui.new_child(UiBuilder::new().max_rect(rect).layout(layout)));
            right -= width + tokens::HEAD_GAP;
        };
        let button = |words, is_on| Button::secondary(words).outlined().head().pressed(is_on);
        let inspect = button("Inspect", self.inspects).tooltip("F12");
        let width = inspect.width(ui);
        from_right(ui, width, &mut |ui| {
            if button("Inspect", self.inspects).tooltip("F12").show(ui).clicked() {
                self.inspects = !self.inspects;
                self.held = None;
            }
        });
        let width = button("States", self.shows_states).width(ui);
        from_right(ui, width, &mut |ui| {
            if button("States", self.shows_states).show(ui).clicked() {
                self.shows_states = !self.shows_states;
            }
        });
        let themes = ["Dark", "Light"];
        let mut theme = usize::from(self.is_light);
        let width = tabs::segmented_width(ui, Segments::Toolbar, &themes, theme);
        from_right(ui, width, &mut |ui| {
            if tabs::segmented(ui, Segments::Toolbar, &themes, &mut theme) {
                self.is_light = theme == 1;
                let setting = if self.is_light { Theme::Light } else { Theme::Dark };
                theme::activate(ui.ctx(), setting);
            }
        });
        let labels = WIDTHS.map(|own| own.0);
        let width = self.width();
        let now = WIDTHS.iter().position(|own| own.1 == width);
        let mut chosen = now.unwrap_or(usize::MAX);
        let width = tabs::segmented_width(ui, Segments::Toolbar, &labels, chosen);
        from_right(ui, width, &mut |ui| {
            if tabs::segmented(ui, Segments::Toolbar, &labels, &mut chosen) {
                self.choose_width(WIDTHS.get(chosen).and_then(|own| own.1));
            }
        });
        let name = self.chosen.as_ref().map_or("Preview", |own| own.name.as_str());
        list::title(ui, name, (right - room.left()).max(0.0));
    }

    /// Draws the view, alone or in its states; what of it was drawn, for the inspector.
    fn middle(&mut self, ui: &mut Ui) -> Vec<Drawn> {
        let palette = theme::palette(ui.ctx());
        let given = self.width();
        ui.painter().rect_filled(ui.max_rect(), 0, palette.deep);
        let guests = if self.shows_states { self.guests() } else { Vec::new() };
        let Some(open) = &mut self.open else {
            let words = match (self.is_building, &self.chosen) {
                (true, None) => "Building the views",
                _ => "No test shows a view yet: app.page(\"..\").shot(\"a name\")",
            };
            let inner = ui.max_rect().shrink(AROUND);
            ui_widgets::within(ui, inner, |ui| {
                elide::label(ui, words, TypeRole::Body, palette.text_secondary);
            });
            return Vec::new();
        };
        if self.shows_states {
            let group = self.groups.get(open.chosen.group);
            let view = View {
                name: open.chosen.name.clone(),
                own: open.stand.own().clone(),
                node: open.node.clone(),
                pose: open.pose.clone(),
            };
            let Some(group) = group else { return Vec::new() };
            let only = self.held.as_ref().map(|own| own.0.as_str());
            let board =
                open.board.get_or_insert_with(|| Board::of(&group.author, &view, &guests, only));
            board.lists(self.inspects);
            let clicks = self.inspects.then(|| hold_clicks(ui));
            board.show(ui, given);
            give_back(ui, clicks);
            return board.drawn();
        }
        open.board = None;
        open.stand.lists(self.inspects);
        let clicks = self.inspects.then(|| hold_clicks(ui));
        let room = ui.max_rect().shrink(AROUND);
        let most = room.width() - HANDLE;
        let mut width = given.unwrap_or(most);
        let high = open.size.map_or(room.height(), |own| own.y.min(room.height()));
        let mut chosen = None;
        let area = egui::ScrollArea::horizontal().id_salt("middle").auto_shrink(false);
        ui_widgets::within(ui, room, |ui| {
            area.show(ui, |ui| {
                let size = vec2(width, high);
                let (rect, _) = ui.allocate_exact_size(size + vec2(HANDLE, 0.0), Sense::hover());
                let page = Rect::from_min_size(rect.min, size);
                board::ground(ui, page);
                let id = ui.scope_id().with((open.chosen.group, &open.chosen.name));
                let mut inner = ui.new_child(UiBuilder::new().scope_id(id).max_rect(page));
                inner.shrink_clip_rect(page);
                open.stand.show(&mut inner);
                // Its line is the view's own edge.
                let bar = Rect::from_min_max(page.right_top(), rect.right_bottom());
                let bar = bar.translate(vec2(-(HANDLE + 1.0) / 2.0, 0.0));
                let range = Rangef::new(NARROWEST, WIDEST);
                let bounds = Bounds { range, default: most };
                let bar = ui_widgets::within(ui, bar, |ui| {
                    splitter::splitter(ui, &mut width, bounds, Axis::Vertical, "Width")
                });
                let is_new = (width.round() - size.x).abs() >= 1.0;
                if is_new && (bar.response.dragged() || bar.committed) {
                    chosen = Some(width.round());
                    ui.ctx().request_repaint();
                }
                if bar.response.hovered() || bar.response.dragged() || bar.response.has_focus() {
                    bar.response.show_tooltip_text(format!("{width:.0}"));
                }
            });
        });
        give_back(ui, clicks);
        let drawn = open.stand.drawn();
        if chosen.is_some() {
            self.choose_width(chosen);
        }
        drawn
    }

    /// What the inspector is about: what is held, or what the pointer is on.
    fn pointed(&mut self, ui: &mut Ui, drawn: &[Drawn], middle: Rect) -> Option<Drawn> {
        // Over the view, so a click holds a node and does nothing in it.
        let over = ui.interact(middle, ui.scope_id().with("inspect"), Sense::click());
        over.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, "Inspect the view"));
        let pointer = over.hover_pos().or_else(|| over.interact_pointer_pos());
        let under = pointer.and_then(|at| inspector::under(drawn, at));
        if over.clicked() {
            let now = under.map(|own| (own.source.clone(), own.id));
            self.held = now.filter(|now| self.held.as_ref() != Some(now));
        }
        let is_held = |own: &&Drawn| {
            self.held.as_ref().is_some_and(|held| held.1 == own.id && held.0 == own.source)
        };
        let held = drawn.iter().find(is_held);
        let above = ui.new_child(UiBuilder::new().max_rect(middle));
        if let Some(own) = under {
            inspector::outline(&above, own, false);
        }
        if let Some(own) = held {
            inspector::outline(&above, own, true);
        }
        held.or(under).cloned()
    }

    /// Hands what the user did to whoever answers for the view, and keeps it for the foot.
    fn hears(&mut self, ctx: &Context) {
        let Some(open) = &mut self.open else { return };
        let mut heard: Vec<(u32, Value)> = open.stand.heard();
        for (action, value) in open.board.iter().flat_map(Board::heard) {
            self.said = Some(told(&open.node, action, &value));
        }
        for (action, value) in heard.drain(..) {
            self.said = Some(told(&open.node, action, &value));
            let Some(answers) = &mut open.answers else { continue };
            if let Some(node) = answers.hears(action, value) {
                open.node = node;
            }
            // Also where it looks as before: that is an answer.
            open.stand.answers(&open.node);
        }
        // One that was just opened, or just answered.
        if open.stand.has_news() {
            ctx.request_repaint();
        }
    }

    /// Lays the words of a build that failed over the foot of the middle.
    fn trouble(&self, ui: &mut Ui, middle: Rect) {
        let shown = self.chosen.as_ref().map(|own| own.group);
        let mut all = self.groups.iter().enumerate();
        let own = all.find_map(|(at, own)| {
            let is_near = shown.is_none_or(|shown| shown == at);
            own.trouble.as_deref().filter(|_| is_near)
        });
        let Some(words) = own else { return };
        let palette = theme::palette(ui.ctx());
        let inner = middle.shrink(AROUND);
        let rect = inner.with_min_y(inner.bottom() - inner.height() * 0.55);
        let line = Stroke::new(1.0, palette.edge_strong);
        let plate = ui.interact(rect, ui.scope_id().with("trouble"), Sense::click());
        plate.widget_info(|| WidgetInfo::labeled(Role::Alert, true, words));
        let radius = tokens::RADIUS_MEDIUM;
        ui.painter().rect(rect, radius, palette.panel, line, egui::StrokeKind::Inside);
        ui_widgets::within(ui, rect.shrink(tokens::SPACE_L), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
                let (mark, _) =
                    ui.allocate_exact_size(vec2(tokens::ICON, tokens::ROW_CONTROL), Sense::hover());
                let center = mark.center();
                ui_widgets::glyph::paint(
                    ui,
                    icons::WARNING_CIRCLE,
                    center,
                    tokens::ICON,
                    palette.error,
                );
                let width = Button::secondary("Copy").width(ui);
                let room = ui.available_width() - width - tokens::SPACE_S;
                let title = "The last save failed. This is the view before it.";
                elide::line(ui, title, TypeRole::Label.font(), palette.text_primary, room);
                ui.add_space((ui.available_width() - width).max(0.0));
                if Button::secondary("Copy").show(ui).clicked() {
                    ui.ctx().copy_text(words.to_owned());
                }
            });
            ui.add_space(tokens::SPACE_S);
            egui::ScrollArea::both().id_salt("words").auto_shrink(false).show(ui, |ui| {
                let words = egui::RichText::new(words).monospace().color(palette.text_primary);
                ui.add(egui::Label::new(words).extend().selectable(true));
            });
        });
    }

    /// What a hand sent, and how the builds go.
    fn foot(&mut self, ui: &mut Ui) {
        let palette = theme::palette(ui.ctx());
        if let Some(saved) = self.saved.take() {
            self.took = Some(self.clock.now().since(saved));
        }
        let took = self.took.map(|own| format!("{:.1} s after the save", own.as_secs_f64()));
        let state = match (self.is_building, took) {
            (true, _) => "Building".to_owned(),
            (false, Some(took)) => took,
            (false, None) => String::new(),
        };
        let inner = ui.max_rect().shrink2(vec2(tokens::HEAD_PAD, 0.0));
        let font = TypeRole::Body.font();
        let wide = elide::width(ui, &state, font.clone()).ceil();
        let high = TypeRole::Body.line_height();
        let row = Rect::from_center_size(inner.center(), vec2(inner.width(), high));
        let right = row.with_min_x(row.right() - wide);
        if !state.is_empty() {
            let room = right.width() + 1.0;
            ui_widgets::within(ui, right.expand2(vec2(1.0, 0.0)), |ui| {
                elide::line(ui, &state, font.clone(), palette.text_secondary, room);
            });
        }
        let (words, ink) = match &self.said {
            Some(own) if own.source.is_empty() => (own.words.clone(), palette.text_primary),
            Some(own) => {
                let source = inspector::shown_source(&own.source);
                (format!("{}   {source}", own.words), palette.text_primary)
            }
            None => {
                ("Click in the view to see what the add-on gets".to_owned(), palette.text_faint)
            }
        };
        let left = row.with_max_x(right.left() - tokens::SPACE_L);
        let at = pos2(left.left(), left.top());
        let left = Rect::from_min_size(at, vec2(left.width().max(0.0), high));
        ui_widgets::within(ui, left, |ui| elide::line(ui, &words, font, ink, left.width()));
    }
}

/// How wide the handle at the edge of a view is.
const HANDLE: f32 = 8.0;

/// Takes the buttons of the mouse from the view for this frame; all events, to give them back.
fn hold_clicks(ui: &Ui) -> Vec<Event> {
    ui.input_mut(|input| {
        let all = input.events.clone();
        input.events.retain(|own| !matches!(own, Event::PointerButton { .. }));
        all
    })
}

fn give_back(ui: &Ui, clicks: Option<Vec<Event>>) {
    if let Some(events) = clicks {
        ui.input_mut(|input| input.events = events);
    }
}

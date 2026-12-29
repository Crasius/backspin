//! Draws what an add-on shows and sends back what the user does to it.
//!
//! - **Every node gets its rect before it is drawn.** [`layout`] first asks the tree how large it
//!   is, then hands out the room, then draws; a view is whole in its first frame, needs no second
//!   pass and moves nothing when its content is replaced by content of the same size.
//! - **Nothing is kept here.** What a user is in the middle of (what is typed, what is folded, how
//!   far it is scrolled) stands in egui's memory under the node's place in the tree, or under its
//!   [`Node::key`], so it survives a new tree.
//! - A place that is about something fills its room ([`fills_its_room`]): a list in it scrolls in
//!   itself. Every other place is as high as its content.

use std::collections::HashMap;

use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use backspin_contract::view::{Node, On, Value};
use egui::{Id, Rect, Sense, Ui, vec2};
use ui_theme::theme::{self, Palette};
use ui_widgets::layout::page;

use crate::layout;
use crate::parts::{Parts, Pictures};
use crate::places::{Added, Places};

/// What a view needs of the app to be drawn.
pub struct Painter<'a> {
    pub places: &'a Places,
    pub pictures: &'a mut dyn Pictures,
    pub parts: &'a mut dyn Parts,
}

/// One view while it is drawn: the painter, whose view it is, and the sizes already asked for.
pub(crate) struct Drawer<'d, 'a> {
    pub painter: &'d mut Painter<'a>,
    pub added: &'d Added,
    pub about: &'d About,
    pub palette: Palette,
    /// The name of the settings row being drawn: its control has none of its own.
    pub setting: Option<&'d str>,
    /// Whether the texts being drawn stand in the middle.
    pub is_centred: bool,
    /// Sizes of this frame, by the node's address: a row inside a row asks for them again.
    pub widths: HashMap<usize, f32>,
    pub heights: HashMap<(usize, u32), f32>,
}

impl<'a> Painter<'a> {
    fn drawer<'d>(&'d mut self, ui: &Ui, (added, about): (&'d Added, &'d About)) -> Drawer<'d, 'a> {
        Drawer {
            added,
            about,
            palette: theme::palette(ui.ctx()),
            setting: None,
            is_centred: false,
            widths: HashMap::new(),
            heights: HashMap::new(),
            painter: self,
        }
    }

    /// Shows a contribution's view and sends what the user does to it. Nothing while there is
    /// nothing. Whether something stands there now.
    pub fn view(&mut self, ui: &mut Ui, added: &Added, about: &About) -> bool {
        let Some(content) = self.places.show(added, about.clone()) else { return false };
        let Content::View(node) = &*content else { return false };
        self.node(ui, added, about, node);
        true
    }

    /// Draws a node that came inside something else: a heading of a group, a mark's detail.
    pub fn node(&mut self, ui: &mut Ui, added: &Added, about: &About, node: &Node) {
        let id = view_id(ui, added, about);
        let mut drawer = self.drawer(ui, (added, about));
        let width = ui.available_width();
        let natural = layout::high(&mut drawer, ui, node, id, width);
        let room = ui.available_height();
        let fills = fills_its_room(&added.contribution.place) && layout::gives_way(node);
        let height = if fills && room.is_finite() { room } else { natural };
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        layout::draw(&mut drawer, ui, node, id, rect);
    }

    /// The width a node likes: for a place that gives it no more, as the head of the window does.
    pub fn width(&mut self, ui: &Ui, added: &Added, about: &About, node: &Node) -> f32 {
        let id = view_id(ui, added, about);
        layout::wide(&mut self.drawer(ui, (added, about)), ui, node, id)
    }

    /// The height a node takes at `width`: for a place that has to know before it draws, as the
    /// preview over the timeline does.
    pub fn height(
        &mut self,
        ui: &Ui,
        (added, about): (&Added, &About),
        node: &Node,
        width: f32,
    ) -> f32 {
        let id = view_id(ui, added, about);
        layout::high(&mut self.drawer(ui, (added, about)), ui, node, id, width)
    }

    /// A whole page below the app's page head: with the pages' padding, scrolling when it is
    /// higher than its room and does not scroll in itself. Whether something stands there now.
    pub fn page(&mut self, ui: &mut Ui, added: &Added, about: &About) -> bool {
        let Some(content) = self.places.show(added, about.clone()) else { return false };
        let Content::View(node) = &*content else { return false };
        if layout::gives_way(node) {
            let side = f32::from(page::PAD_SIDE);
            let pad = vec2(side, f32::from(page::PAD_TOP));
            let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let inner = Rect::from_min_max(rect.min + pad, rect.max - vec2(side, 0.0));
            ui_widgets::within(ui, inner, |ui| self.node(ui, added, about, node));
        } else {
            let salt = view_id(ui, added, about);
            page::area("page of an add-on").id_salt(salt).show(ui, |ui| {
                self.node(ui, added, about, node);
            });
        }
        true
    }
}

impl Drawer<'_, '_> {
    /// Sends the action the node has for `on`; whether it has one.
    pub fn act(&self, node: &Node, on: On, value: Value) -> bool {
        let Some(action) = node.action(on) else { return false };
        self.run(action, value);
        true
    }

    pub fn run(&self, action: u32, value: Value) {
        self.painter.places.act(self.added, self.about, action, value);
    }
}

/// Whether a view here has a room of its own that it fills, so that its lists scroll in it.
const fn fills_its_room(place: &Place) -> bool {
    matches!(
        place,
        Place::Page | Place::Sheet | Place::FirstStart | Place::PlayerPanel | Place::Settings
    )
}

/// What a view's state in egui's memory hangs on.
fn view_id(ui: &Ui, added: &Added, about: &About) -> Id {
    ui.scope_id().with((&added.addon, &added.contribution.id, about))
}

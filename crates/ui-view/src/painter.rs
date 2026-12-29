//! Draws what an add-on shows and sends back what the user does to it.
//!
//! - **Every node gets its rect before it is drawn.** The layout first asks the tree how large it
//!   is, then hands out the room, then draws; a view is whole in its first frame, needs no second
//!   pass and moves nothing when its content is replaced by content of the same size.
//! - **Nothing is kept here.** What a user is in the middle of (what is typed, what is folded, how
//!   far it is scrolled) stands in egui's memory under the node's place in the tree, or under its
//!   [`Node::key`], so it survives a new tree.
//! - A place that is about something fills its room ([`fills_its_room`]): a list in it scrolls in
//!   itself. Every other place is as high as its content.

use std::collections::{HashMap, HashSet};

use backspin_contract::link::About;
use backspin_contract::place::{Content, Contribution, Place};
use backspin_contract::view::{Node, On, Value};
use egui::{Id, Rect, Sense, Ui, vec2};
use ui_theme::theme::{self, Palette};
use ui_widgets::layout::page;

use crate::drag::{self, Target};
use crate::items::{self, Line};
use crate::layout;
use crate::parts::{Parts, Pictures};
use crate::places::{Added, Places};

/// What a view needs of the app to be drawn.
pub struct Painter<'a> {
    pub places: &'a Places,
    pub pictures: &'a mut dyn Pictures,
    pub parts: &'a mut dyn Parts,
}

/// One view while it is drawn: the painter, whose view it is, and what its nodes leave for each
/// other. `'d` is the tree's.
pub(crate) struct Drawer<'d, 'a> {
    pub painter: &'d mut Painter<'a>,
    pub added: &'d Added,
    pub about: &'d About,
    pub palette: Palette,
    pub id: Id,
    /// `Places::answers` of this frame.
    pub answers: u64,
    /// The name of the settings row being drawn: its control has none of its own.
    pub setting: Option<&'d str>,
    /// Whether the texts being drawn stand in the middle.
    pub is_centred: bool,
    /// How deep the item being drawn is in its tree, and whether its tree has any to fold.
    pub level: usize,
    pub has_carets: bool,
    /// The lines of the trees in this view, for the keyboard.
    pub lines: Vec<Line<'d>>,
    /// The innermost node under what is dragged that takes it.
    pub target: Option<Target<'d>>,
    /// Sizes of this frame, by the node's address: a row inside a row asks for them again.
    pub widths: HashMap<usize, f32>,
    pub leasts: HashMap<usize, f32>,
    /// The tables and lists whose rows are lined up already.
    pub lined: HashSet<usize>,
    pub heights: HashMap<(usize, u32), f32>,
}

impl Painter<'_> {
    /// The same painter for a view inside a view.
    fn borrowed(&mut self) -> Painter<'_> {
        Painter { places: self.places, pictures: &mut *self.pictures, parts: &mut *self.parts }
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
        let mut d = Drawer::new(self, (added, about), (theme::palette(ui.ctx()), id));
        let width = ui.available_width();
        let natural = layout::high(&mut d, ui, node, id, width);
        let room = ui.available_height();
        let fills = fills_its_room(&added.contribution.place) && layout::gives_way(node);
        let height = if fills && room.is_finite() { room } else { natural };
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let own = width.min(node.look.max_width.or(node.look.width).unwrap_or(f32::INFINITY));
        let own = Rect::from_min_size(rect.min, vec2(own, height));
        layout::draw(&mut d, ui, node, id, own);
        items::keys(&mut d, ui);
        drag::land(&mut d, ui);
    }

    /// The width a node likes: for a place that gives it no more, as the head of the window does.
    pub fn width(&mut self, ui: &Ui, added: &Added, about: &About, node: &Node) -> f32 {
        let id = view_id(ui, added, about);
        let mut d = Drawer::new(self, (added, about), (theme::palette(ui.ctx()), id));
        layout::wide(&mut d, ui, node, id)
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
        let mut d = Drawer::new(self, (added, about), (theme::palette(ui.ctx()), id));
        layout::high(&mut d, ui, node, id, width)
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

    /// An open sheet of `addon`, as wide as `ui`. Whether something stands there now.
    pub fn sheet(&mut self, ui: &mut Ui, (addon, addon_name): (&str, &str), id: &str) -> bool {
        self.view(ui, &sheet(addon, addon_name, id), &About::None)
    }
}

/// The contribution a sheet's view stands for ([`Places::show_sheet`]).
fn sheet(addon: &str, addon_name: &str, id: &str) -> Added {
    let contribution = Contribution::new(id, Place::Sheet, "");
    Added { addon: addon.to_owned(), addon_name: addon_name.to_owned(), contribution }
}

impl<'d, 'a> Drawer<'d, 'a> {
    fn new(
        painter: &'d mut Painter<'a>,
        (added, about): (&'d Added, &'d About),
        (palette, id): (Palette, Id),
    ) -> Self {
        Self {
            answers: painter.places.answers(added, about),
            painter,
            added,
            about,
            palette,
            id,
            setting: None,
            is_centred: false,
            level: 0,
            has_carets: false,
            lines: Vec::new(),
            target: None,
            widths: HashMap::new(),
            leasts: HashMap::new(),
            lined: HashSet::new(),
            heights: HashMap::new(),
        }
    }

    /// Sends the action the node has for `on`; whether it has one.
    pub fn act(&self, node: &Node, on: On, value: Value) -> bool {
        let Some(action) = node.action(on) else { return false };
        self.run(action, value);
        true
    }

    pub fn run(&self, action: u32, value: Value) {
        self.painter.places.act(self.added, self.about, action, value);
    }

    /// Whether the wall shows what a click on `node` puts there.
    pub fn is_on_wall(&self, node: &Node) -> bool {
        node.look.shows.as_ref().is_some_and(|shows| {
            !shows.key.is_empty()
                && self.painter.parts.on_wall(&self.added.addon).as_ref() == Some(&shows.key)
        })
    }
}

/// The height of a view of another add-on inside this one ([`draw_region`]) at `width`.
pub(crate) fn region_height(
    d: &mut Drawer<'_, '_>,
    ui: &Ui,
    (name, about): (&str, &About),
    (width, gap): (f32, f32),
) -> f32 {
    let places = d.painter.places;
    let mut height = 0.0;
    for added in places.at(&Place::Region(name.to_owned()), None) {
        let Some(content) = places.show(&added, about.clone()) else { continue };
        let Content::View(node) = &*content else { continue };
        let id = view_id(ui, &added, about);
        let palette = d.palette;
        let mut painter = d.painter.borrowed();
        let mut inner = Drawer::new(&mut painter, (&added, about), (palette, id));
        let own = layout::high(&mut inner, ui, node, id, width);
        height += if height > 0.0 { gap + own } else { own };
    }
    height
}

/// The views other add-ons added to a region, below each other.
pub(crate) fn draw_region(
    d: &mut Drawer<'_, '_>,
    ui: &mut Ui,
    (name, about): (&str, &About),
    gap: f32,
) {
    ui.spacing_mut().item_spacing.y = gap;
    let mut painter = d.painter.borrowed();
    for added in painter.places.at(&Place::Region(name.to_owned()), None) {
        painter.view(ui, &added, about);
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

//! Draws what an add-on shows and sends back what the user does to it.
//!
//! - **Every node gets its rect before it is drawn.** The layout first asks the tree how large it
//!   is, then hands out the room, then draws; a view is whole in its first frame, needs no second
//!   pass and moves nothing when its content is replaced by content of the same size.
//! - **Nothing is kept here.** What a user is in the middle of (what is typed, what is folded, how
//!   far it is scrolled) stands in egui's memory under the node's place in the tree, or under its
//!   [`Node::key`], so it survives a new tree.
//! - **A view may hold others** (`Kind::Region`), at most a few in each other and none in itself;
//!   where one is refused a line says so ([`crate::limits`]).
//! - A place that is about something fills its room ([`fills_its_room`]): a list in it scrolls in
//!   itself. Every other place is as high as its content.

use std::cell::{Cell, OnceCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::{Content, Contribution, Place};
use backspin_contract::view::{Node, On, Value};
use egui::accesskit::Role;
use egui::{Id, Rect, Sense, Ui, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::TypeRole;
use ui_theme::theme::{self, Palette};
use ui_widgets::layout::page;

use crate::controls::drag::{self, Target};
use crate::controls::menus;
use crate::layout;
use crate::limits::{self, Refused};
use crate::nodes::items::{self, Line};
use crate::nodes::words;
use crate::parts::{Parts, Pictures};
use crate::places::{Added, Places};

/// What a view needs of the app to be drawn.
///
/// **Ids.** What egui remembers of a view (its focus, a fold, how far it scrolled) hangs on the
/// `Ui` it is drawn into, the contribution, and what the add-on was asked about. So two add-ons,
/// or one asked about two clips, may stand in one `Ui`. One contribution asked about the same
/// thing is the same view: whoever draws it in several places (the headings of a game's wall, the
/// tools of one section) keeps them apart, with a `Ui` per place whose id is made of what the
/// place stands for (the group), not of where it is (`egui::UiBuilder::scope_id`). A debug build
/// paints "First use of widget ID" over those that share one.
pub struct Painter<'a> {
    pub places: &'a Places,
    pub pictures: &'a mut dyn Pictures,
    pub parts: &'a mut dyn Parts,
}

/// One view while it is drawn: the painter, whose view it is, and what its nodes leave for each
/// other. `'d` is the tree's.
pub(crate) struct Drawer<'d, 'a> {
    /// The view's own tree, where it stands, and the regions it stands in.
    root: &'d Node,
    /// How deep the tree is, once a region in it asks.
    levels: OnceCell<usize>,
    room: Rect,
    nest: Nest,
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
    /// Whether the buttons being drawn have no outline: they stand on a field's own ground.
    pub is_plain: bool,
    /// How deep the item being drawn is in its tree, and whether its tree has any to fold.
    pub level: usize,
    pub has_carets: bool,
    /// What the field over a line's name is called, in a list that says so.
    pub naming: Option<&'d str>,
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

/// The regions around a view.
#[derive(Clone)]
struct Nest {
    names: Vec<String>,
    /// How deep all views around it are together.
    levels: usize,
    /// How many nodes the views in regions may still have, in this pass over the page.
    left: Rc<Cell<usize>>,
    /// Whether the outermost view's place never listens to keys: it is on every page.
    is_quiet: bool,
}

impl Nest {
    fn around(added: &Added) -> Self {
        let place = &added.contribution.place;
        let names = match place {
            Place::Region(name) => vec![name.clone()],
            _ => Vec::new(),
        };
        let left = Rc::new(Cell::new(limits::NESTED));
        Self { names, levels: 0, left, is_quiet: *place == Place::Status }
    }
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
        self.nested(ui, (added, about), node, Nest::around(added));
    }

    fn nested(&mut self, ui: &mut Ui, (added, about): (&Added, &About), node: &Node, nest: Nest) {
        let id = view_id(ui, added, about);
        let is_outermost = nest.levels == 0;
        let mut d = Drawer::new(self, (added, about, node), (theme::palette(ui.ctx()), id), nest);
        let width = ui.available_width();
        let natural = layout::high(&mut d, ui, node, id, width);
        let room = ui.available_height();
        let fills = fills_its_room(&added.contribution.place) && layout::gives_way(node);
        let height = if fills && room.is_finite() { room } else { natural };
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let own = width.min(node.look.max_width.or(node.look.width).unwrap_or(f32::INFINITY));
        let own = Rect::from_min_size(rect.min, vec2(own, height));
        d.room = own;
        if is_outermost {
            // Measuring took as much as drawing takes.
            d.nest.left.set(limits::NESTED);
        }
        layout::draw(&mut d, ui, node, id, own);
        items::keys(&mut d, ui);
        drag::land(&mut d, ui);
    }

    /// The keys of a view that work on the whole page while nobody types: those of its root's menu,
    /// those of its [`Kind::Opener`]s, and those with Ctrl in the menu of the line the wall shows.
    /// Whoever has the place calls this, also while it does not draw it.
    ///
    /// [`Kind::Opener`]: backspin_contract::view::Kind::Opener
    pub fn keys(&mut self, ui: &Ui, added: &Added, about: &About) {
        if ui_theme::keys::is_typing(ui.ctx()) || !ui.is_enabled() {
            return;
        }
        let Some(content) = self.places.show(added, about.clone()) else { return };
        let Content::View(node) = &*content else { return };
        let look = (theme::palette(ui.ctx()), view_id(ui, added, about));
        let mut d = Drawer::new(self, (added, about, node), look, Nest::around(added));
        menus::keys(&d, ui, &node.look.menu, true);
        menus::page_keys(&mut d, ui, node);
    }

    /// The width a node likes: for a place that gives it no more, as the head of the window does.
    pub fn width(&mut self, ui: &Ui, added: &Added, about: &About, node: &Node) -> f32 {
        let id = view_id(ui, added, about);
        let look = (theme::palette(ui.ctx()), id);
        let mut d = Drawer::new(self, (added, about, node), look, Nest::around(added));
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
        let look = (theme::palette(ui.ctx()), id);
        let mut d = Drawer::new(self, (added, about, node), look, Nest::around(added));
        layout::high(&mut d, ui, node, id, width)
    }

    /// A whole page below the app's page head: with the pages' padding, scrolling when it is
    /// higher than its room and does not scroll in itself. Whether something stands there now.
    pub fn page(&mut self, ui: &mut Ui, added: &Added, about: &About) -> bool {
        self.page_under(ui, (added, about), |_| {})
    }

    /// [`Self::page`] under what `head` draws at its start, without space between items: it scrolls
    /// away with the page, stands still over one that scrolls in itself, and is there before the
    /// page has anything to show.
    pub fn page_under(
        &mut self,
        ui: &mut Ui,
        (added, about): (&Added, &About),
        head: impl FnOnce(&mut Ui),
    ) -> bool {
        let content = self.places.show(added, about.clone());
        let node = match content.as_deref() {
            Some(Content::View(node)) => Some(node),
            _ => None,
        };
        let head = |ui: &mut Ui| {
            let space = std::mem::take(&mut ui.spacing_mut().item_spacing);
            head(ui);
            ui.spacing_mut().item_spacing = space;
        };
        if let Some(node) = node.filter(|node| layout::gives_way(node)) {
            let side = f32::from(page::PAD_SIDE);
            let pad = vec2(side, f32::from(page::PAD_TOP));
            let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let inner = Rect::from_min_max(rect.min + pad, rect.max - vec2(side, 0.0));
            ui_widgets::within(ui, inner, |ui| {
                head(ui);
                let below = ui.available_rect_before_wrap();
                ui_widgets::within(ui, below, |ui| self.node(ui, added, about, node));
            });
        } else {
            let salt = view_id(ui, added, about);
            page::area("page of an add-on").id_salt(salt).show(ui, |ui| {
                head(ui);
                if let Some(node) = node {
                    self.node(ui, added, about, node);
                }
            });
        }
        node.is_some()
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
        (added, about, root): (&'d Added, &'d About, &'d Node),
        (palette, id): (Palette, Id),
        nest: Nest,
    ) -> Self {
        Self {
            root,
            levels: OnceCell::new(),
            room: Rect::NOTHING,
            nest,
            answers: painter.places.answers(added, about),
            painter,
            added,
            about,
            palette,
            id,
            setting: None,
            is_centred: false,
            is_plain: false,
            level: 0,
            has_carets: false,
            naming: None,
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

    /// Whether the keys of a menu on this view work now: while something in it has the focus. A
    /// view that is on every page listens to none, or it would take the app's own.
    pub fn listens(&self, ui: &Ui) -> bool {
        let Some(focused) = ui.memory(egui::Memory::focused).filter(|_| !self.nest.is_quiet) else {
            return false;
        };
        let place = ui.ctx().read_response(focused);
        place.is_some_and(|own| self.room.contains_rect(own.rect) && own.layer_id == ui.layer_id())
    }

    /// Whether the wall shows what a click on `node` puts there.
    pub fn is_on_wall(&self, node: &Node) -> bool {
        node.look.shows.as_ref().is_some_and(|shows| {
            !shows.key.is_empty()
                && self.painter.parts.on_wall(&self.added.addon).as_ref() == Some(&shows.key)
        })
    }
}

/// A view another add-on has in a region, or why it is not shown.
type InRegion = (Rc<Added>, Result<Rc<Content>, Refused>);

/// The height of the line that stands for a view that is not shown.
const LINE: f32 = 20.0;

/// The views in the region `name`, and what lies around them.
fn views_in(d: &Drawer<'_, '_>, name: &str, about: &About) -> (Vec<InRegion>, Nest) {
    let mut nest = d.nest.clone();
    let is_in_itself = nest.names.iter().any(|own| own == name);
    let is_too_deep = nest.names.len() >= limits::REGIONS;
    nest.names.push(name.to_owned());
    nest.levels += d.levels.get_or_init(|| limits::size(d.root).levels);
    let places = d.painter.places;
    let mut views = Vec::new();
    for added in places.at(&Place::Region(name.to_owned()), None) {
        // One that lies in itself is not asked for: each would ask for the next.
        if is_in_itself || is_too_deep {
            views.push((added, Err(Refused::Large)));
            continue;
        }
        let Some(content) = places.show(&added, about.clone()) else { continue };
        let Content::View(node) = &*content else { continue };
        let own = limits::size(node);
        let is_small = nest.levels + own.levels <= limits::LEVELS && own.nodes <= nest.left.get();
        if is_small {
            nest.left.set(nest.left.get() - own.nodes);
        }
        views.push((added, if is_small { Ok(content) } else { Err(Refused::Large) }));
    }
    (views, nest)
}

/// The height the views of other add-ons in a region take below each other at `width`.
pub(crate) fn region_height(
    d: &mut Drawer<'_, '_>,
    ui: &Ui,
    (name, about): (&str, &About),
    (width, gap): (f32, f32),
) -> f32 {
    let (views, nest) = views_in(d, name, about);
    let mut height = 0.0;
    for (added, content) in views {
        let own = match content.as_deref() {
            Ok(Content::View(node)) => {
                let look = (d.palette, view_id(ui, &added, about));
                let mut painter = d.painter.borrowed();
                let view = (&*added, about, node);
                let mut inner = Drawer::new(&mut painter, view, look, nest.clone());
                layout::high(&mut inner, ui, node, look.1, width)
            }
            _ => LINE,
        };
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
    let (views, nest) = views_in(d, name, about);
    let ink = d.palette.text_secondary;
    let mut painter = d.painter.borrowed();
    for (added, content) in views {
        match content.as_deref() {
            Ok(Content::View(node)) => painter.nested(ui, (&added, about), node, nest.clone()),
            Ok(_) => {}
            Err(why) => {
                let words = limits::words(*why, &added.addon_name);
                let size = vec2(ui.available_width(), LINE);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let _said = words::name(ui, rect, Role::Label, &words);
                let galley = text::line(ui, &words, TypeRole::Small.font(), ink, rect.width());
                ui.painter().galley(rect.min, galley, ink);
            }
        }
    }
}

/// Whether a view here has a room of its own that it fills, so that its lists scroll in it.
const fn fills_its_room(place: &Place) -> bool {
    matches!(
        place,
        Place::Page
            | Place::Sheet
            | Place::FirstStart
            | Place::PlayerPanel
            | Place::PlayerDetails
            | Place::Settings
    )
}

/// What a view's state in egui's memory hangs on.
fn view_id(ui: &Ui, added: &Added, about: &About) -> Id {
    ui.scope_id().with((&added.addon, &added.contribution.id, about))
}

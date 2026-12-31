//! Draws what an add-on shows and sends back what the user does to it.
//!
//! - **Every node gets its rect before it is drawn.** The core (`bsp_view`) first asks the tree how large it
//!   is, then hands out the room, then draws; a view is whole in its first frame, needs no second
//!   pass and moves nothing when its content is replaced by content of the same size.
//! - **Nothing is kept here.** What a user is in the middle of (what is typed, what is folded, how
//!   far it is scrolled) stands in egui's memory under the node's place in the tree, or under its
//!   [`Node::key`], so it survives a new tree.
//! - **A view may hold others** (`Kind::Region`), at most a few in each other and none in itself;
//!   where one is refused a line says so (`crate::limits`). It may stand around or instead of
//!   something, and holds that too (`Kind::Original`, [`crate::areas`]).
//! - A place that is about something fills its room (`fills_its_room`): a list in it scrolls in
//!   itself. Every other place is as high as its content.

use std::cell::OnceCell;
use std::collections::HashMap;

use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use backspin_contract::view::{Keys as HeldKeys, Node, Played};
use bsp_view::{Id, View, root_id};
use egui::{Rect, ScrollArea, Sense, Ui, Vec2, vec2};
use ui_theme::theme::{self, Palette};
use ui_widgets::keeps;
use ui_widgets::layout::page;

use crate::areas::nest::Nest;
use crate::areas::{Guests, Keys, Pressed, Seen, Stand, Walk, region};
use crate::controls::drag;
use crate::controls::menus::{self, Picked};
use crate::limits;
use crate::nodes::clips::order;
use crate::nodes::items::{self, Line};
use crate::parts::{Parts, Pictures};
use crate::places::{Added, Places, Run};
use crate::players::{Players, Whose};
use crate::sheet::cards::Cards;
use crate::stage::{area, eid, hands, lifted, scrolling};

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
    /// The clips that play in it, where the place has any ([`crate::players`]).
    pub players: Option<&'a mut dyn Players>,
    /// What the view it draws stands around or instead of.
    pub(crate) stand: Option<Stand<'a>>,
    /// What lies around what it draws, where that is an area of the app.
    pub(crate) nest: Option<Nest>,
    pub(crate) paints: Paints,
    /// Who goes where in the tree it draws, where an add-on arranges others.
    pub(crate) guests: Option<Guests<'a>>,
}

/// What becomes of what a painter is given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Paints {
    /// It is drawn, and hears the user.
    #[default]
    All,
    /// It is painted and is about a moment ago: nothing in it takes a hand, a key or the focus.
    Only,
    /// Nothing: it is only asked who would be there. While it is not known what a view stands
    /// around, what is measured holds for the widths alone.
    Nothing,
}

impl Paints {
    /// The same for something that takes no input.
    pub const fn at_most_painted(self) -> Self {
        match self {
            Self::All | Self::Only => Self::Only,
            Self::Nothing => Self::Nothing,
        }
    }
}

/// The app's hand on one view: the painter, whose view it is, and what its nodes leave for each
/// other beside what the core keeps. `'d` is the tree's.
#[expect(clippy::struct_excessive_bools, reason = "each says something of its own")]
pub(crate) struct Hand<'d, 'a> {
    /// The view's own tree, where it stands, and the regions it stands in.
    root: &'d Node,
    /// How deep the tree is, once a region in it asks.
    levels: OnceCell<usize>,
    room: Rect,
    nest: Nest,
    /// The add-on has not answered about this subject yet: what the user does goes nowhere.
    is_resting: bool,
    /// How wide each region in it was when it was asked for its height, by the node's address.
    asked: Vec<(usize, f32)>,
    pub painter: &'d mut Painter<'a>,
    pub added: &'d Added,
    pub about: &'d About,
    pub palette: Palette,
    pub id: Id,
    /// The name of the settings row being drawn: its control has none of its own.
    pub setting: Option<&'d str>,
    /// The same of the app's own row that the whole view is the control of.
    pub row: Option<&'d str>,
    /// It is a page: its outermost view hears its keys wherever the keyboard is.
    pub is_page: bool,
    /// Whether the buttons being drawn have no outline: they stand on a field's own ground.
    pub is_plain: bool,
    /// How deep the item being drawn is in its tree.
    pub level: usize,
    /// What the field over a line's name is called, in a list that says so.
    pub naming: Option<&'d str>,
    /// The lines of the trees in this view, for the keyboard.
    pub lines: Vec<Line<'d>>,
    /// The room of the place the view stands in, as far as it is seen.
    pub place: bsp_view::Size,
    /// What the user picked in its menus, until it is drawn ([`menus::picked`]).
    pub picked: Vec<Picked>,
    /// Whether a clip was drawn in it, and how many of those in one line there was room for, by the
    /// node.
    pub has_clips: bool,
    pub shown: Vec<(Id, usize)>,
    /// What the cards of a stage have beside the view, while it is one.
    pub cards: Option<Cards<'d>>,
    /// The ids egui has for the app's own controls ([`Self::knows`]).
    controls: HashMap<Id, egui::Id>,
}

/// One view while it is drawn.
pub(crate) type Drawer<'d, 'a> = View<'d, Hand<'d, 'a>>;

/// A view to be drawn: whose it is, what it is about, and what lies around it.
pub(crate) struct OneView<'v> {
    pub added: &'v Added,
    pub about: &'v About,
    pub node: &'v Node,
    /// The name of the row it is the control of.
    pub row: Option<&'v str>,
    pub nest: Nest,
    /// What its state in egui's memory hangs on.
    pub id: Id,
    pub room: Room,
    pub is_page: bool,
    pub is_resting: bool,
}

/// The room a view is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Room {
    /// As high as it is.
    Its,
    /// One it fills when it can, so that its lists scroll in it.
    Filled,
    /// The same, and it scrolls as a whole where it is higher and nothing in it does.
    Given,
}

impl<'a> Painter<'a> {
    pub fn new(
        places: &'a Places,
        pictures: &'a mut dyn Pictures,
        parts: &'a mut dyn Parts,
    ) -> Self {
        let (players, stand, nest, guests) = (None, None, None, None);
        Self { places, pictures, parts, players, stand, nest, paints: Paints::All, guests }
    }

    /// The same with players for the clips in what it draws.
    #[must_use]
    pub fn with_players(self, players: &'a mut dyn Players) -> Self {
        Self { players: Some(players), ..self }
    }

    /// The painter of a page that is the area `area` of the app: what it draws there in any way is
    /// closed with it ([`Places::left_area`]).
    #[must_use]
    pub fn of_area(self, area: &str) -> Self {
        Self { nest: Some(Nest::default().rooted(area)), ..self }
    }

    /// The hand on a view as it stands in `ui`, to ask it something.
    pub(crate) fn hand<'d>(
        &'d mut self,
        ui: &Ui,
        own: (&'d Added, &'d About, &'d Node),
    ) -> (Drawer<'d, 'a>, Id) {
        self.hand_at(ui, ui.scope_id(), own)
    }

    /// The same for a view that is drawn in the scope `at`.
    fn hand_at<'d>(
        &'d mut self,
        ui: &Ui,
        at: egui::Id,
        own: (&'d Added, &'d About, &'d Node),
    ) -> (Drawer<'d, 'a>, Id) {
        let (added, about, node) = own;
        let id = view_id(at, (added, about), Some(node));
        let nest = Nest::around(added, self.nest.as_ref());
        let mut d = Hand::view(self, own, (theme::palette(ui.ctx()), id), nest);
        d.stage.place = seen(ui);
        (d, id)
    }
}

impl Painter<'_> {
    /// The same painter for a view inside a view, which stands around nothing.
    pub fn borrowed(&mut self) -> Painter<'_> {
        self.standing(None)
    }

    /// The same for one that stands around or instead of something.
    pub(crate) fn standing<'s>(&'s mut self, stand: Option<Stand<'s>>) -> Painter<'s> {
        let Self { places, pictures, parts, players, nest, paints, .. } = self;
        Painter {
            places,
            pictures: &mut **pictures,
            parts: &mut **parts,
            players: lent(players),
            stand,
            nest: nest.clone(),
            paints: *paints,
            guests: None,
        }
    }

    /// Whether what add-ons have in `area` by an older way than an area ([`crate::areas::Held`])
    /// stands somewhere else now, among the others: the app's own part goes without it.
    pub fn has_moved(&self, area: &str) -> bool {
        self.nest.as_ref().is_some_and(|nest| nest.has_moved(area))
    }

    /// The same for an area of the app that lies in `nest`.
    pub(crate) fn inside(&mut self, nest: &Nest) -> Painter<'_> {
        Painter { nest: Some(nest.clone()), ..self.standing(None) }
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
        self.node_in(ui, (added, about), node, (None, false));
    }

    /// Draws the control an add-on has at the end of a row of the app called `row`: a control without a
    /// name of its own has that one.
    pub fn control(
        &mut self,
        ui: &mut Ui,
        (added, about): (&Added, &About),
        node: &Node,
        row: &str,
    ) {
        self.node_in(ui, (added, about), node, (Some(row), false));
    }

    fn node_in(
        &mut self,
        ui: &mut Ui,
        (added, about): (&Added, &About),
        node: &Node,
        (row, is_page): (Option<&str>, bool),
    ) {
        let nest = Nest::around(added, self.nest.as_ref());
        let is_filled = fills_its_room(&added.contribution.place);
        let room = if is_filled { Room::Filled } else { Room::Its };
        let id = view_id(ui.scope_id(), (added, about), Some(node));
        let is_resting = false;
        self.nested(ui, OneView { added, about, node, row, nest, id, room, is_page, is_resting });
    }

    pub(crate) fn nested(&mut self, ui: &mut Ui, own: OneView<'_>) {
        let OneView { added, about, node, row, nest, id, room, is_page, is_resting } = own;
        let is_resting = is_resting || self.paints == Paints::Only;
        if is_resting {
            // Not even the focus; it looks as before.
            ui.visuals_mut().disabled_alpha = 1.0;
            ui.disable();
        }
        let mut d = Hand::view(self, (added, about, node), (theme::palette(ui.ctx()), id), nest);
        (d.stage.is_resting, d.stage.is_page, d.stage.row) = (is_resting, is_page, row);
        let width = ui.available_width();
        d.stage.place = seen(ui);
        d.begin(ui, node, id, width);
        d.hear(ui);
        let natural = d.high(ui, node, id, width);
        let height = ui.available_height();
        let fills = room != Room::Its && height.is_finite() && d.gives_way(ui, node);
        if fills || room != Room::Given || natural <= height + 0.5 {
            d.put_down(ui, (node, id), vec2(width, if fills { height } else { natural }));
        } else {
            let area = ScrollArea::vertical().id_salt(eid(id)).auto_shrink(false);
            let salt = scrolling::known(ui, eid(id));
            scrolling::show_carried(area, ui, (salt, false), |ui| {
                d.put_down(ui, (node, id), vec2(width, natural));
            });
        }
    }

    /// The keys of a view that work on the whole page while nobody types: those of its root's menu,
    /// those of its [`Kind::Opener`]s, and those with Ctrl in the menu of the line the wall shows; as
    /// far as they are there in a place that is `width` wide. Whoever has the place calls this, also
    /// while it does not draw it.
    ///
    /// [`Kind::Opener`]: backspin_contract::view::Kind::Opener
    pub fn keys(&mut self, ui: &Ui, added: &Added, about: &About, width: f32) {
        if ui_theme::keys::is_typing(ui.ctx()) || !ui.is_enabled() {
            return;
        }
        let Some(content) = self.places.show(added, about.clone()) else { return };
        let Content::View(node) = &*content else { return };
        let (mut d, id) = self.hand(ui, (added, about, node));
        d.begin(ui, node, id, width);
        Walk { by: &mut Keys }.view(ui, &mut d, (node, id), width);
    }

    /// Calls `look` with every node of a view that is there in a place that is `width` wide, and
    /// whose it is: not with what is behind a closed line, and not with what its condition takes out.
    /// The view is drawn in the scope `at` ([`Ui::scope_id`]), which knows the lines the user opened.
    pub fn each_seen(
        &mut self,
        (ui, at): (&Ui, egui::Id),
        (added, about): (&Added, &About),
        (node, width): (&Node, f32),
        look: &mut dyn FnMut(&Added, &About, &Node),
    ) {
        let (mut d, id) = self.hand_at(ui, at, (added, about, node));
        d.begin(ui, node, id, width);
        Walk { by: &mut Seen(look) }.view(ui, &mut d, (node, id), width);
    }

    /// Does what a click does on each node of a view that is there in a place that is `width` wide and of
    /// which `is_pressed` says that its key was: also what a click on it does here, at this time. The
    /// scope is that of [`Self::each_seen`]. It is asked of nothing that cannot be used, nor of a view whose
    /// add-on does not run ([`Places::run_of`]).
    pub fn press(
        &mut self,
        (ui, at): (&Ui, egui::Id),
        (added, about): (&Added, &About),
        (node, width): (&Node, f32),
        is_pressed: &mut dyn FnMut(&Node) -> bool,
    ) {
        let (mut d, id) = self.hand_at(ui, at, (added, about, node));
        d.begin(ui, node, id, width);
        Walk { by: &mut Pressed(is_pressed) }.view(ui, &mut d, (node, id), width);
    }

    /// Does what a click on `own` does, a node of the view `node` that a page draws in its place. The view
    /// itself is drawn in the scope `at` ([`Ui::scope_id`]).
    pub fn click(
        &mut self,
        (ui, at): (&Ui, egui::Id),
        (added, about): (&Added, &About),
        (node, own): (&Node, &Node),
    ) {
        let (mut d, id) = self.hand_at(ui, at, (added, about, node));
        d.begin(ui, node, id, ui.available_width());
        clicks(&mut d, ui, own);
    }

    /// The width a node likes: for a place that gives it no more, as the head of the window does.
    pub fn width(&mut self, ui: &Ui, added: &Added, about: &About, node: &Node) -> f32 {
        let (mut d, id) = self.hand(ui, (added, about, node));
        d.begin(ui, node, id, ui.available_width());
        d.wide(ui, node, id)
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
        let (mut d, id) = self.hand(ui, (added, about, node));
        d.begin(ui, node, id, width);
        d.high(ui, node, id, width)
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
        let pad = vec2(f32::from(page::PAD_SIDE), f32::from(page::PAD_TOP));
        // The space below a page that fills its room: none where the page goes on.
        let mut below = |node: &Node| {
            let mut d = self.hand(ui, (added, about, node)).0;
            d.gives_way(ui, node).then(|| if d.runs_out(ui, node) { 0.0 } else { pad.y })
        };
        if let Some((node, below)) = node.and_then(|node| Some((node, below(node)?))) {
            let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let inner = Rect::from_min_max(rect.min + pad, rect.max - vec2(pad.x, below));
            ui_widgets::within(ui, inner, |ui| {
                head(ui);
                let below = ui.available_rect_before_wrap();
                let own = |ui: &mut Ui| self.node_in(ui, (added, about), node, (None, true));
                ui_widgets::within(ui, below, own);
            });
        } else {
            let salt = view_id(ui.scope_id(), (added, about), node);
            let area = page::area("page of an add-on").id_salt(eid(salt));
            let id = scrolling::known(ui, eid(salt));
            scrolling::show_carried(area, ui, (id, false), |ui| {
                head(ui);
                if let Some(node) = node {
                    self.node_in(ui, (added, about), node, (None, true));
                }
            });
        }
        node.is_some()
    }
}

/// The players of a painter for one that lives shorter.
pub(crate) fn lent<'s>(
    players: &'s mut Option<&mut dyn Players>,
) -> Option<&'s mut (dyn Players + 's)> {
    match players {
        Some(own) => Some(&mut **own),
        None => None,
    }
}

/// What is left to do with a view that is measured.
trait PutDown<'d> {
    /// Draws its tree where `ui` stands, and does what the user does to it.
    fn put_down(&mut self, ui: &mut Ui, own: (&'d Node, Id), size: Vec2);
}

impl<'d> PutDown<'d> for Drawer<'d, '_> {
    fn put_down(&mut self, ui: &mut Ui, own: (&'d Node, Id), size: Vec2) {
        lay(self, ui, own, size);
        done(self, ui);
    }
}

/// Draws a node where `ui` stands. What the user does in it happens once all of its view is drawn
/// ([`done`]).
pub(crate) fn lay<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, (node, id): (&'d Node, Id), size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let most = node.look.max_width.or(node.look.width).unwrap_or(f32::INFINITY);
    let own = Rect::from_min_size(rect.min, vec2(size.x.min(most), size.y));
    d.stage.stands_in(own);
    d.draw(ui, node, id, area(own));
}

/// A click on `node` that no pointer made.
pub(crate) fn clicks(d: &mut Drawer<'_, '_>, ui: &Ui, node: &Node) {
    d.clicked_with(ui, node, HeldKeys::default());
    // The view may be drawn already, or not at all.
    ui.ctx().request_repaint();
}

/// The view is drawn: what the hands did in it happens.
pub(crate) fn done(d: &mut Drawer<'_, '_>, ui: &mut Ui) {
    // A field that the user types in: egui lets go of it with Escape before anybody is asked.
    if ui_theme::keys::is_typing(ui.ctx())
        && hands::focused(ui).is_some_and(|(own, _)| d.stage.room.intersects(own))
    {
        keeps::keep_typed(ui.ctx(), egui::Key::Escape);
    }
    d.stage.keeps_players();
    if d.stage.has_clips {
        let order = order::of(d, ui);
        d.stage.painter.parts.stand(eid(d.stage.id), order);
    }
    menus::picked(d);
    d.finish(ui);
    items::keys(d, ui);
    if !d.stage.is_resting() {
        drag::land(d, ui);
    }
    lifted::follows(d, ui);
}

impl<'d, 'a> Hand<'d, 'a> {
    /// A view about to be laid out.
    pub fn view(
        painter: &'d mut Painter<'a>,
        (added, about, root): (&'d Added, &'d About, &'d Node),
        (palette, id): (Palette, Id),
        nest: Nest,
    ) -> Drawer<'d, 'a> {
        let (answers, heard) =
            (painter.places.answers(added, about), painter.places.done_with(added, about));
        let probe = painter.places.probe();
        let hand = Self {
            root,
            levels: OnceCell::new(),
            room: Rect::NOTHING,
            nest,
            is_resting: false,
            asked: Vec::new(),
            painter,
            added,
            about,
            palette,
            id,
            setting: None,
            row: None,
            is_page: false,
            is_plain: false,
            level: 0,
            naming: None,
            lines: Vec::new(),
            place: bsp_view::Size::default(),
            picked: Vec::new(),
            has_clips: false,
            shown: Vec::new(),
            cards: None,
            controls: HashMap::new(),
        };
        View::new(hand, answers, heard).watched(probe)
    }

    /// The app's own control `own` was drawn: the core calls it so from now on in this frame.
    pub fn knows(&mut self, own: egui::Id) -> Id {
        let id = Id::of(own);
        self.controls.insert(id, own);
        id
    }

    /// The id egui has for the core's.
    pub fn known(&self, id: Id) -> egui::Id {
        self.controls.get(&id).copied().unwrap_or_else(|| eid(id))
    }

    /// Whether the add-on hears what the user does in it now.
    pub fn is_heard(&self) -> bool {
        !self.is_resting && self.painter.places.hears(self.added, self.about)
    }

    /// Whether it takes no input for now.
    pub const fn is_resting(&self) -> bool {
        self.is_resting
    }

    /// It takes none, for a part of a view that takes none.
    pub const fn rests(&mut self, is_resting: bool) {
        self.is_resting = is_resting;
    }

    /// The id of `node` in the view's own tree.
    pub fn id_in_view(&self, node: &Node) -> Id {
        region::id_in((self.root, self.id), node).unwrap_or(self.id)
    }

    /// The layout asks the region `node` how high it is at `width`.
    pub fn is_asked_at(&mut self, node: &Node, width: f32) {
        let node = std::ptr::from_ref(node).addr();
        self.asked.retain(|(own, _)| *own != node);
        self.asked.push((node, width));
    }

    /// How wide the region `node` is as the layout asked last.
    pub fn asked_at(&self, node: &Node) -> Option<f32> {
        let node = std::ptr::from_ref(node).addr();
        self.asked.iter().find(|(own, _)| *own == node).map(|(_, width)| *width)
    }

    /// How many of the clips of `node` had room in its one line, where that was not all.
    pub fn shown_of(&self, node: Id) -> Option<usize> {
        self.shown.iter().find(|(own, _)| *own == node).map(|(_, shown)| *shown)
    }

    /// The view stands in `room`.
    pub fn stands_in(&mut self, room: Rect) {
        self.room = room;
    }

    /// Whose the player called `key` is: that of all parts of what the add-on shows here, whichever of them
    /// this view is.
    pub fn whose<'k>(&self, key: &'k str, own: &'k Played) -> Whose<'k> {
        Whose { view: self.whole(), key, own, run: self.run() }
    }

    /// The run of the add-on that this view is of now; none for one the user cannot do anything with.
    pub fn run(&self) -> Option<Run> {
        self.painter.places.run_of(self.added, self.about).filter(|_| !self.is_resting)
    }

    /// The players, for what the user has them do: only while the add-on whose view it is runs.
    pub fn players_of_now(&mut self) -> Option<&mut (dyn Players + 'a)> {
        self.run()?;
        self.painter.players.as_deref_mut()
    }

    fn whole(&self) -> egui::Id {
        let Added { addon, contribution, .. } = self.added;
        egui::Id::unique(("players", addon, &contribution.id, self.about))
    }

    /// The view is drawn: what plays in it plays on.
    fn keeps_players(&mut self) {
        let whole = self.whole();
        if let Some(players) = &mut self.painter.players {
            players.drawn(whole);
        }
    }

    /// What lies around a region of this view.
    pub fn nest(&self) -> Nest {
        self.nest.deeper(*self.levels.get_or_init(|| limits::size(self.root).levels))
    }

    /// The view's own tree.
    pub const fn root(&self) -> &'d Node {
        self.root
    }

    /// Whether the keys of a menu on this view work now: while something in it has the focus. A
    /// view that is on every page listens to none, or it would take the app's own.
    pub fn listens(&self, ui: &Ui) -> bool {
        let place = ui_theme::keys::focused(ui.ctx()).filter(|_| !self.nest.is_quiet());
        place.is_some_and(|own| self.room.contains_rect(own.rect) && own.layer_id == ui.layer_id())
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

/// The room of a place, as far as it is seen.
pub(crate) fn seen(ui: &Ui) -> bsp_view::Size {
    let height = ui.available_height().min(ui.clip_rect().height());
    bsp_view::Size::new(ui.available_width(), height)
}

/// What a view's state in egui's memory hangs on.
fn view_id(at: egui::Id, (added, about): (&Added, &About), node: Option<&Node>) -> Id {
    whole_id(Id::of(at.with((&added.addon, &added.contribution.id, about))), node)
}

/// The id of `node`, which is all that a view with this id shows. Called something else it is another
/// one: the page of another player begins where nobody typed or scrolled.
pub(crate) fn whole_id(id: Id, node: Option<&Node>) -> Id {
    node.map_or(id, |node| root_id(id, node))
}

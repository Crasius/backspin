//! A page with an area, a host that is played, and the add-ons that stand in it.

use std::cell::RefCell;
use std::rc::Rc;

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::encode;
use backspin_contract::link::{About, AddonState, Condition, FromHost, ToHost};
use backspin_contract::message::ViewId;
use backspin_contract::package::{Package, Setup};
use backspin_contract::place::{Content, Contribution, Place, Stands};
use backspin_contract::view::{Kind, Node, On, TextStyle, Value, Weight};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Context, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support;

use crate::Painter;
use crate::areas::{self, Held, SeenIn, Spot, Surface, Walk};
use crate::places::{Added, Places};
use crate::tests::bench::{Host, NothingKept, Painted, Stage, node, on, text};

pub(super) const PLAYER: &str = "backspin/player";
pub(super) const TIMELINE: &str = "backspin/player/timeline";
pub(super) const CONTROLS: &str = "backspin/player/controls";

/// How high the page's own timeline and controls are.
pub(super) const LOW: f32 = 40.0;
/// A frame of the harness, in seconds.
const STEP: f32 = 0.02;
/// So many frames later no view of the clip before stands any more.
pub(super) const TOO_LONG: usize = 15;

/// The page's own player: a picture over a timeline and controls. Each part is a button that says
/// its name.
#[derive(Default)]
pub(super) struct Own {
    pub drawn: Vec<(String, Rect)>,
    /// The scope each was drawn in.
    pub scopes: Vec<(String, egui::Id)>,
    /// What add-ons have on the page's timeline by an older way, and what they have so in the player,
    /// as views of their own.
    pub marks: Vec<Rc<Added>>,
    pub parts: Vec<Rc<Added>>,
    /// Whether the page's own player was drawn without the latter.
    pub is_bare: bool,
    pub clicked: Vec<String>,
    about: About,
    game: Option<String>,
}

impl Surface for Own {
    fn high(&mut self, _: &Ui, _: &mut Painter<'_>, area: &str, width: f32) -> f32 {
        if area == PLAYER { width / 2.0 } else { LOW }
    }

    fn draw(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, area: &str, rect: Rect) {
        self.drawn.push((area.to_owned(), rect));
        self.scopes.push((area.to_owned(), ui.scope_id()));
        let own = ui.interact(rect, egui::Id::unique(area), Sense::click());
        own.widget_info(|| WidgetInfo::labeled(Role::Button, true, area));
        if own.clicked() {
            self.clicked.push(area.to_owned());
        }
        if area == PLAYER {
            self.is_bare = painter.has_moved(PLAYER);
            let line = |up: f32| {
                let bottom = rect.bottom() - up * LOW;
                Rect::from_min_max(pos2(rect.left(), bottom - LOW), pos2(rect.right(), bottom))
            };
            let (about, game) = (self.about.clone(), self.game.clone());
            let spot = Spot { area, about: &about, game: game.as_deref() };
            areas::show(ui, painter, self, spot.at(TIMELINE), line(1.0));
            areas::show(ui, painter, self, spot.at(CONTROLS), line(0.0));
        }
    }

    fn walk(
        &mut self,
        ui: &Ui,
        painter: &mut Painter<'_>,
        (area, width): (&str, f32),
        walk: &mut Walk<'_>,
    ) {
        if area == PLAYER {
            let (about, game) = (self.about.clone(), self.game.clone());
            let spot = Spot { area, about: &about, game: game.as_deref() };
            for part in [TIMELINE, CONTROLS] {
                walk.area(ui, painter, self, spot.at(part), width);
            }
        }
    }

    fn held(&self, area: &str) -> Vec<Held> {
        let (all, seen_in) = match area {
            TIMELINE => (&self.marks, SeenIn::Apps),
            PLAYER => (&self.parts, SeenIn::Itself),
            _ => return Vec::new(),
        };
        let held = |added| Held { added, about: self.about.clone(), seen_in };
        all.iter().cloned().map(held).collect()
    }
}

/// An add-on that adds something, `own`, and maybe more.
pub(super) struct Who {
    pub id: &'static str,
    pub own: Contribution,
    pub also: Vec<Contribution>,
    pub opens: Vec<&'static str>,
}

/// `id` stands so in `area`, with its id as the title.
pub(super) fn who(id: &'static str, stands: Stands, area: &str) -> Who {
    let place = Place::Region(area.to_owned());
    let own = Contribution { stands, ..Contribution::new("own", place, format!("The {id}")) };
    Who { id, own, also: Vec::new(), opens: Vec::new() }
}

/// `id` with a page of its own, in which it opens these regions.
pub(super) fn owner(id: &'static str, opens: &[&'static str]) -> Who {
    let own = Contribution::new("own", Place::Page, id);
    Who { id, own, also: Vec::new(), opens: opens.to_vec() }
}

impl Who {
    pub fn added(&self) -> Added {
        let (addon, addon_name) = (self.id.to_owned(), self.id.to_owned());
        Added { addon, addon_name, stamp: 0, contribution: self.own.clone() }
    }

    pub fn for_game(mut self, game: &str) -> Self {
        self.own.game = Some(game.to_owned());
        self
    }

    pub fn called(mut self, title: &str) -> Self {
        self.own.title = title.to_owned();
        self
    }

    /// `<id>/also` stands so in another area.
    pub fn also(mut self, stands: Stands, area: &str) -> Self {
        let place = Place::Region(area.to_owned());
        self.also.push(Contribution { stands, ..Contribution::new("also", place, "Also") });
        self
    }

    /// With regions of its own.
    pub fn opens(mut self, regions: &[&'static str]) -> Self {
        self.opens = regions.to_vec();
        self
    }

    fn state(self, condition: Condition) -> AddonState {
        let regions = self.opens.into_iter().map(str::to_owned).collect();
        let contributions = std::iter::once(self.own).chain(self.also).collect();
        let setup = Setup { contributions, regions, ..Setup::default() };
        let (id, name) = (self.id.to_owned(), self.id.to_owned());
        let package = Package { id, name, setup, ..Package::default() };
        AddonState { package, is_on: true, condition, ..AddonState::default() }
    }
}

pub(super) struct Town {
    pub host: Host,
    pub places: Rc<Places>,
    pub own: Own,
    /// The room the player has.
    pub room: Rect,
    /// The page of an add-on that stands there instead.
    pub page: Option<Added>,
    /// The page laid itself out for a player so wide first, before it knew the room it has.
    pub laid_for: Option<f32>,
    /// How many answers there were.
    revision: RefCell<u64>,
    pictures: Painted,
    parts: Stage,
}

impl Town {
    fn frame(&mut self, ui: &mut Ui) {
        self.places.begin_frame();
        self.own.drawn.clear();
        self.own.scopes.clear();
        self.room = ui.max_rect();
        let mut painter = Painter::new(&self.places, &mut self.pictures, &mut self.parts);
        if let Some(page) = &self.page {
            painter.view(ui, page, &About::None);
            return;
        }
        let (about, game) = (self.own.about.clone(), self.own.game.clone());
        let spot = Spot { area: PLAYER, about: &about, game: game.as_deref() };
        if let Some(width) = self.laid_for {
            areas::resolve(ui, &mut painter, &mut self.own, spot, width);
        }
        areas::keys(ui, &mut painter, &mut self.own, spot, self.room.width());
        areas::show(ui, &mut painter, &mut self.own, spot, self.room);
    }

    /// The host tells who there is, all of them on.
    pub fn there_are(&self, all: Vec<Who>) {
        self.there_are_but_off(all, &[]);
    }

    /// The same with these switched off.
    pub fn there_are_but_off(&self, all: Vec<Who>, off: &[&str]) {
        let state = |own: Who| {
            let is_on = !off.contains(&own.id);
            AddonState { is_on, ..own.state(Condition::Working) }
        };
        self.tell(FromHost::Addons(all.into_iter().map(state).collect()));
    }

    /// Those that are there, `id` in another condition.
    pub fn is_now(&self, id: &str, condition: &Condition) {
        let mut all = self.places.addons().as_ref().clone();
        for own in all.iter_mut().filter(|own| own.package.id == id) {
            own.condition.clone_from(condition);
        }
        self.tell(FromHost::Addons(all));
    }

    /// `id` ended, and runs again.
    pub fn starts_again(&self, id: &str) {
        self.is_now(id, &Condition::Stopped("crashed".to_owned()));
        self.is_now(id, &Condition::Working);
    }

    pub fn hides(&self, id: &str, piece: &str) {
        let mut addons = self.places.addons().to_vec();
        for own in addons.iter_mut().filter(|own| own.package.id == id) {
            own.hidden = vec![piece.to_owned()];
        }
        self.tell(FromHost::Addons(addons));
    }

    pub fn tell(&self, message: FromHost) {
        self.host.to_app.borrow_mut().push_back(message);
    }

    /// The view the page asked `id` for last; `<id>/also` is the other one it has.
    fn asked(&self, id: &str, of: impl Fn(&About) -> bool) -> Option<ViewId> {
        let (id, own) = id.split_once('/').unwrap_or((id, "own"));
        self.host.said.borrow().iter().rev().find_map(|message| match message {
            ToHost::Show { view, addon, contribution, about }
                if addon == id && contribution == own && of(about) =>
            {
                Some(*view)
            }
            _ => None,
        })
    }

    /// How often the page asked `id` for something to show.
    pub fn times_asked(&self, id: &str) -> usize {
        let said = self.host.said.borrow();
        let is_it = |own: &&ToHost| matches!(own, ToHost::Show { addon, .. } if addon == id);
        said.iter().filter(is_it).count()
    }

    pub fn is_asked(&self, id: &str) -> bool {
        self.asked(id, is_for_a_view).is_some()
    }

    /// `id`, which was asked for it, says whether it is there at all.
    pub fn is_there(&self, id: &str, is_there: bool) {
        let content = if is_there { Content::View(Node::default()) } else { Content::Nothing };
        self.answer(self.asked(id, |own| !is_for_a_view(own)), &content);
    }

    /// Whether the view `id` was asked for last is closed again.
    pub fn is_closed(&self, id: &str) -> bool {
        let view = self.asked(id, is_for_a_view).expect("it was asked");
        self.host.said.borrow().iter().any(|own| matches!(own, ToHost::Hide(gone) if *gone == view))
    }

    pub fn is_asked_about(&self, id: &str, about: &About) -> bool {
        self.asked(id, |own| own == about).is_some()
    }

    /// `id` answers what it was asked last.
    pub fn answers(&self, id: &str, content: &Content) {
        self.answer(self.asked(id, is_for_a_view), content);
    }

    /// `id` answers what it was asked last of this.
    pub fn shows_about(&self, id: &str, about: &About, view: Node) {
        self.answer(self.asked(id, |own| own == about), &Content::View(view));
    }

    /// `id` answers with something this Backspin cannot read.
    pub fn answers_unreadable(&self, id: &str) {
        self.sends(self.asked(id, is_for_a_view), Blob(vec![0xff; 3]));
    }

    fn answer(&self, view: Option<ViewId>, content: &Content) {
        self.sends(view, Blob(encode(content)));
    }

    fn sends(&self, view: Option<ViewId>, content: Blob) {
        let view = view.expect("it was asked");
        *self.revision.borrow_mut() += 1;
        let revision = *self.revision.borrow();
        self.tell(FromHost::Shown { view, revision, content });
    }

    pub fn shows(&self, id: &str, view: Node) {
        self.answers(id, &Content::View(view));
    }

    /// The actions the user did in views.
    pub fn acts(&self) -> Vec<u32> {
        let said = self.host.said.borrow();
        let acts = said.iter().filter_map(|message| match message {
            ToHost::Act { action, .. } => Some(*action),
            _ => None,
        });
        acts.collect()
    }

    /// The texts the user's actions in views brought.
    pub fn texts(&self) -> Vec<String> {
        let said = self.host.said.borrow();
        let texts = said.iter().filter_map(|message| match message {
            ToHost::Act { value: Value::Text(own), .. } => Some(own.clone()),
            _ => None,
        });
        texts.collect()
    }

    /// Where the page drew its own `area`, once at most.
    pub fn drew(&self, area: &str) -> Option<Rect> {
        let mut own = self.own.drawn.iter().filter(|(name, _)| name == area);
        let first = own.next().map(|(_, rect)| *rect);
        assert!(own.next().is_none(), "{area} is there twice");
        first
    }

    /// Another clip is on the page.
    pub fn goes_to(&mut self, clip: u128, game: &str) {
        self.own.about = About::Clip(ClipId(clip));
        self.own.game = Some(game.to_owned());
    }
}

/// Whether what is asked is what the add-on shows, not only whether it is there.
fn is_for_a_view(about: &About) -> bool {
    !matches!(about, About::Whether(_))
}

pub(super) type Page = Harness<'static, Town>;

/// The page before there is any add-on.
pub(super) fn page() -> Page {
    let host = Host::default();
    let places = Rc::new(Places::new(Box::new(host.clone()), Box::new(NothingKept)));
    let about = About::Clip(ClipId(1));
    let own = Own { about, game: Some("league".to_owned()), ..Own::default() };
    let (pictures, parts) = (Painted::default(), Stage::default());
    let (room, revision) = (Rect::NOTHING, RefCell::default());
    let (page, laid_for) = (None, None);
    let town = Town { host, places, own, room, page, laid_for, revision, pictures, parts };
    let mut page = Harness::builder()
        .with_size(vec2(600.0, 400.0))
        .with_step_dt(STEP)
        .with_context_setup(|ctx: &Context| {
            test_support::install_with(ctx, Theme::Dark);
            ui_widgets::install(ctx);
        })
        .build_ui_state(|ui, town: &mut Town| town.frame(ui), town);
    page.step();
    page
}

/// The page with these add-ons on, each switched on by the user in this order, and asked by now.
pub(super) fn page_with(all: Vec<Who>) -> Page {
    let mut page = page();
    let ids: Vec<_> = all.iter().map(|own| own.id).collect();
    page.state().there_are(all);
    page.step();
    for id in ids {
        page.state().places.switch(id, true);
    }
    page.step();
    page
}

/// The add-on's own words, or a button that says them.
pub(super) fn words(words: &str) -> Node {
    text(TextStyle::Body, words)
}

pub(super) fn button(label: &str, action: u32) -> Node {
    let kind =
        Kind::Button { label: label.into(), icon: None, weight: Weight::Normal, is_busy: false };
    on(node(kind, Vec::new()), On::Click, action)
}

pub(super) fn original() -> Node {
    node(Kind::Original, Vec::new())
}

pub(super) fn region(name: &str) -> Node {
    with(name, Vec::new())
}

/// A region with what stands there by itself.
pub(super) fn with(name: &str, inside: Vec<Node>) -> Node {
    node(Kind::Region { name: name.to_owned(), subject: Blob::default() }, inside)
}

pub(super) fn column(all: Vec<Node>) -> Node {
    node(Kind::Column, all)
}

/// Whether the page says `words` somewhere.
pub(super) fn says(page: &Page, words: &str) -> bool {
    page.query_by_label(words).is_some()
}

/// Where it says them.
pub(super) fn at(page: &Page, words: &str) -> Rect {
    page.get_by_label(words).rect()
}

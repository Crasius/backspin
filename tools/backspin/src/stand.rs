//! One view on its own, without Backspin: the app's painter, and a stand-in for all it asks of the
//! app. [`crate::shot`] draws one into a file, [`crate::preview`] into its window.
//!
//! The add-on's pictures are its own, read from its folder; a clip shows a landscape and plays
//! without a film ([`clips`]), and the big parts of the app are plain surfaces ([`Surfaces`]). What
//! stands around or instead of an area has the areas in it as such surfaces too, each with its name.
//!
//! What other add-ons have in its regions stands there as in the app ([`Guest`]), from what their
//! own tests show. A region is about one match, and their test about another: they show the same
//! for each.

mod clips;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use backspin_contract::area::{self, is_inside};
use backspin_contract::clip::{ClipId, Span};
use backspin_contract::link::{About, AddonState, FromHost, ToHost};
use backspin_contract::message::ViewId;
use backspin_contract::op::SheetKind;
use backspin_contract::package::{Package, Setup};
use backspin_contract::place::{Content, Contribution, Place};
use backspin_contract::view::{Kind, Node, Picture, Shows, Value};
use backspin_contract::{Blob, encode};
use bsp_view::{Drawn, Forced, Probe};
use egui::accesskit::Role;
use egui::{
    Color32, ColorImage, Context, Id, Rect, Response, Sense, TextureHandle, TextureOptions, Ui,
    Vec2, WidgetInfo, vec2,
};
use image::RgbaImage;
use ui_theme::text;
use ui_theme::theme::{self, tokens, tokens::TypeRole};
use ui_view::areas::{self, Spot, Surface};
use ui_view::sheet::{self, Open};
use ui_view::{Added, Kept, Link, Own, Painter, Parts, Pick, Pictures, Places, Shown};
use ui_widgets::layout::{dialog, page};

use self::clips::Clips;

/// Around a view that is no page of its own.
const PAD: f32 = tokens::SPACE_L;

/// What stands around a view at `place`, both sides together.
pub(crate) fn around(place: &Place) -> Vec2 {
    if *place == Place::Page {
        2.0 * vec2(f32::from(page::PAD_SIDE), f32::from(page::PAD_TOP))
    } else {
        Vec2::splat(2.0 * PAD)
    }
}

/// Whose views they are.
#[derive(Clone, Debug)]
pub(crate) struct Author {
    pub id: String,
    pub name: String,
    /// Where its pictures lie.
    pub folder: PathBuf,
}

/// What somebody has in a region, as a test of theirs shows it.
#[derive(Clone, Debug)]
pub(crate) struct Guest {
    pub author: Author,
    pub own: Contribution,
    pub node: Node,
}

/// One view that is open.
pub(crate) struct Stand {
    places: Places,
    host: Rc<Host>,
    probe: Rc<Probe>,
    forced: Forced,
    added: Added,
    /// How it stands over the app, when it is a sheet.
    sheet: Option<SheetKind>,
    art: Art,
    surfaces: Surfaces,
    clips: Clips,
}

impl Stand {
    /// Shows `node` as what `own` has there, in the states that are `forced`.
    pub fn new(author: &Author, (own, node): (&Contribution, &Node), forced: Forced) -> Self {
        let host = Rc::new(Host::default());
        let places = Places::new(Box::new(Line(Rc::clone(&host))), Box::new(NothingKept));
        let probe = Rc::new(Probe::new(forced.clone()));
        places.watch(Rc::clone(&probe));
        let (addon, addon_name) = (author.id.clone(), author.name.clone());
        let added = Added { addon, addon_name, stamp: 0, contribution: always(own) };
        let folders = HashMap::from([(added.addon.clone(), author.folder.clone())]);
        let art = Art { folders, made: HashMap::new() };
        let (sheet, surfaces, clips) = (None, Surfaces, Clips::default());
        let mut own = Self { places, host, probe, forced, added, sheet, art, surfaces, clips };
        own.stands_with(&[]);
        own.answers(node);
        own
    }

    /// These have something in its regions, and nobody else.
    pub fn stands_with(&mut self, guests: &[Guest]) {
        let is_itself = |own: &&Guest| {
            own.author.id == self.added.addon && own.own.id == self.added.contribution.id
        };
        let mut all = vec![(self.added.clone(), None)];
        for own in guests.iter().filter(|own| !is_itself(own)) {
            let Author { id, name, folder } = &own.author;
            let contribution = always(&own.own);
            let (addon, addon_name) = (id.clone(), name.clone());
            let added = Added { addon, addon_name, stamp: 0, contribution };
            self.art.folders.entry(id.clone()).or_insert_with(|| folder.clone());
            let node = with_its_own(&own.node, &added);
            all.push((added, Some(node)));
        }
        // As with add-ons that were just switched on: the first one has an area nobody has.
        let mut picks: Vec<Pick> = Vec::new();
        for own in all.iter().filter_map(|own| Pick::of(&own.0)) {
            if !picks.iter().any(|before| before.area == own.area) {
                picks.push(own);
            }
        }
        self.host.has(all);
        self.places.set_picks(picks);
    }

    /// It is a sheet that stands over the app like this.
    pub const fn stands_over(&mut self, sheet: Option<SheetKind>) {
        self.sheet = sheet;
    }

    /// The add-on answers with `node`: what the user is in the middle of stays.
    pub fn answers(&self, node: &Node) {
        let mut node = with_its_own(node, &self.added);
        self.forced.say(&mut node);
        self.host.now_shows(&node);
    }

    /// What it is among the things its add-on has.
    pub const fn own(&self) -> &Contribution {
        &self.added.contribution
    }

    /// What the user did since the last time that an add-on hears of: the number of the action, and
    /// what goes with it.
    pub fn heard(&self) -> Vec<(u32, Value)> {
        self.host.heard.take()
    }

    /// Whether the next frame shows something else: the painter takes an answer at the start of one.
    pub fn has_news(&self) -> bool {
        !self.host.waiting.borrow().is_empty()
    }

    /// Lists what is drawn from now on, for [`Self::drawn`], or nothing any more.
    pub fn lists(&self, is_on: bool) {
        self.probe.lists(is_on);
    }

    /// What the last frame drew, from the bottom up.
    pub fn drawn(&self) -> Vec<Drawn> {
        self.probe.take()
    }

    fn painter(&mut self, ctx: &Context) -> (Painter<'_>, &Added) {
        self.places.begin_frame();
        self.clips.begin_frame(ctx);
        let Self { places, added, art, surfaces, clips, .. } = self;
        (Painter::new(places, art, surfaces).with_players(clips), added)
    }

    /// Draws it in the room of `ui` as it stands in the app: a page with the pages' own margins,
    /// scrolling where it is higher than that, a dialog and a stage in their frames.
    pub fn show(&mut self, ui: &mut Ui) {
        match self.sheet {
            Some(SheetKind::Dialog) => self.dialog(ui),
            Some(SheetKind::Stage) => {
                let (mut painter, added) = self.painter(ui.ctx());
                painter.stage(ui, open(added));
            }
            None if self.added.contribution.place == Place::Page => {
                let (mut painter, added) = self.painter(ui.ctx());
                painter.page(ui, added, &About::None);
            }
            _ => self.whole(ui),
        }
    }

    /// Draws it as a dialog in the middle of the window.
    fn dialog(&mut self, ui: &Ui) {
        let (mut painter, added) = self.painter(ui.ctx());
        let (id, width) = (Id::unique("dialog"), sheet::width(painter.places, added));
        let around = 2.0 * tokens::SPACE_3XL + dialog::padding().sum().y;
        let tallest = ui.ctx().content_rect().height() - around;
        dialog::show(ui.ctx(), id, width, |ui| painter.dialog(ui, open(added), tallest));
    }

    /// Draws all of it in the room of `ui`, which [`Self::high`] gave.
    pub fn whole(&mut self, ui: &mut Ui) {
        let inner = ui.max_rect().shrink(PAD);
        let (mut painter, added) = self.painter(ui.ctx());
        if let Some(spot) = spot(added) {
            areas::show(ui, &mut painter, &mut Surfaces, spot, inner);
        } else {
            ui_widgets::within(ui, inner, |ui| painter.view(ui, added, &About::None));
        }
    }

    /// How high all of it is, `width` wide.
    pub fn high(&mut self, ui: &Ui, width: f32) -> f32 {
        let (mut painter, added) = self.painter(ui.ctx());
        if let Some(spot) = spot(added) {
            let width = width - 2.0 * PAD;
            return areas::high(ui, &mut painter, &mut Surfaces, spot, width) + 2.0 * PAD;
        }
        let content = painter.places.show(added, About::None);
        let Some(Content::View(node)) = content.as_deref() else { return 2.0 * PAD };
        painter.height(ui, (added, &About::None), node, width - 2.0 * PAD) + 2.0 * PAD
    }
}

/// A sheet that nothing stands over.
const fn open(added: &Added) -> Open<'_> {
    let title = added.contribution.title.as_str();
    Open { added, title, from: None, is_on_top: true, goes: None }
}

/// What is there whatever clip and game it is for: a test showed it.
fn always(own: &Contribution) -> Contribution {
    let Contribution { id, place, stands, title, icon, group, order, .. } = own.clone();
    Contribution { stands, icon, group, order, ..Contribution::new(id, place, title) }
}

/// The view with the regions it opens under the id of its add-on. A test calls that as it likes, and
/// the app draws such a region for its owner alone.
fn with_its_own(node: &Node, added: &Added) -> Node {
    fn each(node: &mut Node, rename: &impl Fn(&mut String)) {
        if let Kind::Region { name, .. } = &mut node.kind {
            rename(name);
        }
        node.children.iter_mut().for_each(|own| each(own, rename));
    }
    let place = &added.contribution.place;
    let stands_in = |name: &str| matches!(place, Place::Region(area) if is_inside(name, area));
    let mut node = node.clone();
    each(&mut node, &|name| {
        if let Some((_, short)) = name.split_once('/')
            && !area::is_the_apps(name)
            && !stands_in(name)
        {
            *name = format!("{}/{short}", added.addon);
        }
    });
    node
}

/// The area the view stands around or instead of.
fn spot(added: &Added) -> Option<Spot<'_>> {
    let Place::Region(area) = &added.contribution.place else { return None };
    Some(Spot { area, about: &About::None, game: None })
}

/// An add-on and what it has, by their ids.
type Whose = (String, String);

/// The host's side of the view and its guests.
#[derive(Default)]
struct Host {
    /// Whose the view itself is: only what a hand does in it is heard.
    own: RefCell<Whose>,
    shows: RefCell<BTreeMap<Whose, Blob>>,
    revision: Cell<u64>,
    /// The views the app asked for.
    open: RefCell<BTreeMap<ViewId, Whose>>,
    waiting: RefCell<VecDeque<FromHost>>,
    heard: RefCell<Vec<(u32, Value)>>,
}

impl Host {
    /// Whoever is there: first the view itself, which goes on showing what it shows, then its
    /// guests, each with what it shows.
    fn has(&self, all: Vec<(Added, Option<Node>)>) {
        let mut addons: Vec<AddonState> = Vec::new();
        let mut shows = BTreeMap::new();
        for (at, (own, node)) in all.into_iter().enumerate() {
            let whose = (own.addon.clone(), own.contribution.id.clone());
            let before = self.shows.borrow_mut().remove(&whose);
            shows.insert(whose.clone(), node.as_ref().map(written).or(before).unwrap_or_default());
            if at == 0 {
                self.own.replace(whose);
            }
            let is_it = |state: &&mut AddonState| state.package.id == own.addon;
            if let Some(state) = addons.iter_mut().find(is_it) {
                state.package.setup.contributions.push(own.contribution);
                continue;
            }
            let setup = Setup { contributions: vec![own.contribution], ..Setup::default() };
            let (id, name) = (own.addon, own.addon_name);
            let package = Package { id, name, setup, ..Package::default() };
            addons.push(AddonState { package, is_on: true, ..AddonState::default() });
        }
        self.shows.replace(shows);
        self.waiting.borrow_mut().push_back(FromHost::Addons(addons));
        self.revision.set(self.revision.get() + 1);
        self.open.borrow().iter().for_each(|(&view, whose)| self.tells(view, whose));
    }

    fn now_shows(&self, node: &Node) {
        let own = self.own.borrow();
        self.shows.borrow_mut().insert(own.clone(), written(node));
        self.revision.set(self.revision.get() + 1);
        let open = self.open.borrow();
        let its = open.iter().filter(|(_, whose)| **whose == *own);
        its.for_each(|(&view, whose)| self.tells(view, whose));
    }

    fn tells(&self, view: ViewId, whose: &Whose) {
        let Some(content) = self.shows.borrow().get(whose).cloned() else { return };
        let revision = self.revision.get();
        self.waiting.borrow_mut().push_back(FromHost::Shown { view, revision, content });
    }
}

fn written(node: &Node) -> Blob {
    Blob(encode(&Content::View(node.clone())))
}

/// The app's end of the line to it.
struct Line(Rc<Host>);

impl Link for Line {
    fn send(&self, message: ToHost) {
        match message {
            ToHost::Show { view, addon, contribution, .. } => {
                let whose = (addon, contribution);
                self.0.tells(view, &whose);
                self.0.open.borrow_mut().insert(view, whose);
            }
            ToHost::Hide(view) => _ = self.0.open.borrow_mut().remove(&view),
            ToHost::Act { view, action, value, .. } => {
                if self.0.open.borrow().get(&view) == Some(&*self.0.own.borrow()) {
                    self.0.heard.borrow_mut().push((action, value));
                }
                self.0.waiting.borrow_mut().push_back(FromHost::Done(view));
            }
            _ => {}
        }
    }

    fn receive(&self) -> Option<FromHost> {
        self.0.waiting.borrow_mut().pop_front()
    }
}

struct NothingKept;

impl Kept for NothingKept {
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn keep(&self, _: &str, _: &[u8]) {}
}

/// The add-ons' own pictures from their folders, and those of clips; every other one is painted.
struct Art {
    /// By the id of the add-on.
    folders: HashMap<String, PathBuf>,
    made: HashMap<(String, Picture), Option<TextureHandle>>,
}

impl Pictures for Art {
    fn picture(&mut self, ctx: &Context, addon: &str, picture: &Picture, _: Vec2) -> Shown {
        let folder = self.folders.get(addon);
        let made = self.made.entry((addon.to_owned(), picture.clone())).or_insert_with(|| {
            let image = match picture {
                Picture::Asset(path) => read(&folder?.join(path))?,
                Picture::Clip(clip) => clips::landscape(*clip, Span(0))?,
                Picture::ClipAt { clip, at } => clips::landscape(*clip, *at)?,
                other => painted(&format!("{other:?}")),
            };
            Some(ctx.load_texture("shot", image, TextureOptions::LINEAR))
        });
        made.as_ref().map_or(Shown::Missing, |own| Shown::Ready(own.id(), own.resolution_vec2()))
    }
}

fn read(file: &Path) -> Option<ColorImage> {
    colors(&image::open(file).ok()?.to_rgba8())
}

fn colors(image: &RgbaImage) -> Option<ColorImage> {
    let size = [usize::try_from(image.width()).ok()?, usize::try_from(image.height()).ok()?];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

/// Two colours into each other, others for every name.
fn painted(name: &str) -> ColorImage {
    let seed = name.bytes().fold(7_u8, |sum, byte| sum.wrapping_mul(31) ^ byte);
    let mut image = ColorImage::filled([64, 36], Color32::BLACK);
    for (at, pixel) in image.pixels_mut().iter_mut().enumerate() {
        let part = u8::try_from(at / 64 * 3).unwrap_or(0);
        *pixel = Color32::from_rgb(seed / 2 + part / 2, 90 - part / 2, 140 - seed / 3 + part / 3);
    }
    image
}

/// The app's own big parts, as plain surfaces.
struct Surfaces;

impl Parts for Surfaces {
    fn title_of(&self, clip: ClipId) -> Option<String> {
        Some(format!("Clip {}", clip.0))
    }

    fn touched(&mut self, _: ClipId, _: &Response, _: Own) {}

    fn show_on_wall(&mut self, _: &str, _: &Shows) {}

    fn on_wall(&self, _: &str) -> Option<String> {
        None
    }

    fn close(&mut self) {}
}

/// How high the areas that do not take the room there is are.
const AREA: f32 = 96.0;

impl Surface for Surfaces {
    fn high(&mut self, _: &Ui, _: &mut Painter<'_>, area: &str, width: f32) -> f32 {
        let fills = area::named(area).is_some_and(|own| own.fills);
        if fills { width * 9.0 / 16.0 } else { AREA.min(width) }
    }

    fn draw(&mut self, ui: &mut Ui, _: &mut Painter<'_>, area: &str, rect: Rect) {
        let palette = theme::palette(ui.ctx());
        ui.painter().rect_filled(rect, tokens::RADIUS_MEDIUM, palette.field);
        let ink = palette.text_secondary;
        let words = text::line(ui, area, TypeRole::Small.font(), ink, rect.width());
        let own = ui.interact(rect, ui.scope_id().with(area), Sense::hover());
        own.widget_info(|| WidgetInfo::labeled(Role::Label, true, area));
        ui.painter().galley(rect.center() - words.size() / 2.0, words, ink);
    }
}

#[cfg(test)]
mod tests;

//! One view on its own, without Backspin: the app's painter, and a stand-in for all it asks of the
//! app. [`crate::shot`] draws one into a file, [`crate::preview`] into its window.
//!
//! The add-on's pictures are its own, read from its folder; a clip's is a painted one, and the big
//! parts of the app are plain surfaces ([`Surfaces`]). What stands around or instead of an area has
//! the areas in it as such surfaces too, each with its name.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use backspin_contract::area::{self, is_inside};
use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, AddonState, FromHost, ToHost};
use backspin_contract::message::ViewId;
use backspin_contract::package::{Package, Setup};
use backspin_contract::place::{Content, Contribution, Place, Stands};
use backspin_contract::view::{Node, Picture, Shows, Value};
use backspin_contract::{Blob, encode};
use bsp_view::{Drawn, Forced, Probe};
use egui::accesskit::Role;
use egui::{
    Color32, ColorImage, Context, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo,
    vec2,
};
use ui_theme::text;
use ui_theme::theme::{self, tokens, tokens::TypeRole};
use ui_view::areas::{self, Spot, Surface};
use ui_view::{Added, Kept, Link, Painter, Parts, Pick, Pictures, Places, Shown};
use ui_widgets::layout::page;

/// A clip on the wall.
const CLIP: Vec2 = Vec2::new(208.0, 117.0);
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

/// One view that is open.
pub(crate) struct Stand {
    places: Places,
    host: Rc<Host>,
    probe: Rc<Probe>,
    forced: Forced,
    added: Added,
    art: Art,
    surfaces: Surfaces,
}

impl Stand {
    /// Shows `node` at `place`, in the states that are `forced`.
    pub fn new(
        author: &Author,
        (place, stands, node): (&Place, Stands, &Node),
        forced: Forced,
    ) -> Self {
        let host = Rc::new(Host::default());
        let places = Places::new(Box::new(Line(Rc::clone(&host))), Box::new(NothingKept));
        let probe = Rc::new(Probe::new(forced.clone()));
        places.watch(Rc::clone(&probe));
        let own = Contribution::new("view", place.clone(), author.name.as_str());
        let contribution = Contribution { stands, ..own };
        let id = opens(place, node).unwrap_or(&author.id).to_owned();
        let added = Added { addon: id, addon_name: author.name.clone(), contribution };
        host.has(&added);
        places.set_picks(Pick::of(&added).into_iter().collect());
        let art = Art { folder: author.folder.clone(), made: HashMap::new() };
        let own = Self { places, host, probe, forced, added, art, surfaces: Surfaces };
        own.answers(node);
        own
    }

    /// The add-on answers with `node`: what the user is in the middle of stays.
    pub fn answers(&self, node: &Node) {
        let mut node = node.clone();
        self.forced.say(&mut node);
        self.host.now_shows(node);
    }

    pub const fn place(&self) -> &Place {
        &self.added.contribution.place
    }

    /// How it stands there, in an area.
    pub const fn stands(&self) -> Stands {
        self.added.contribution.stands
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

    fn painter(&mut self) -> (Painter<'_>, &Added) {
        self.places.begin_frame();
        let Self { places, added, art, surfaces, .. } = self;
        (Painter::new(places, art, surfaces), added)
    }

    /// Draws it in the room of `ui` as it stands in the app: a page with the pages' own margins,
    /// scrolling where it is higher than that.
    pub fn show(&mut self, ui: &mut Ui) {
        if self.added.contribution.place == Place::Page {
            let (mut painter, added) = self.painter();
            painter.page(ui, added, &About::None);
        } else {
            self.whole(ui);
        }
    }

    /// Draws all of it in the room of `ui`, which [`Self::high`] gave.
    pub fn whole(&mut self, ui: &mut Ui) {
        let inner = ui.max_rect().shrink(PAD);
        let (mut painter, added) = self.painter();
        if let Some(spot) = spot(added) {
            areas::show(ui, &mut painter, &mut Surfaces, spot, inner);
        } else {
            ui_widgets::within(ui, inner, |ui| painter.view(ui, added, &About::None));
        }
    }

    /// How high all of it is, `width` wide.
    pub fn high(&mut self, ui: &Ui, width: f32) -> f32 {
        let (mut painter, added) = self.painter();
        if let Some(spot) = spot(added) {
            let width = width - 2.0 * PAD;
            return areas::high(ui, &mut painter, &mut Surfaces, spot, width) + 2.0 * PAD;
        }
        let content = painter.places.show(added, About::None);
        let Some(Content::View(node)) = content.as_deref() else { return 2.0 * PAD };
        painter.height(ui, (added, &About::None), node, width - 2.0 * PAD) + 2.0 * PAD
    }
}

/// Whose the regions are that a view opens. A test calls the add-on as it likes, and the app draws
/// such a region for its owner alone.
fn opens<'n>(place: &Place, node: &'n Node) -> Option<&'n str> {
    let stands_in = |name: &str| matches!(place, Place::Region(area) if is_inside(name, area));
    let regions = node.regions().into_iter().map(|(name, _)| name);
    let mut own = regions.filter(|name| !area::is_the_apps(name) && !stands_in(name));
    own.next()?.split('/').next()
}

/// The area the view stands around or instead of.
fn spot(added: &Added) -> Option<Spot<'_>> {
    let Place::Region(area) = &added.contribution.place else { return None };
    Some(Spot { area, about: &About::None, game: None })
}

/// The host's side: whatever is asked for is the one view.
#[derive(Default)]
struct Host {
    content: RefCell<Blob>,
    revision: Cell<u64>,
    /// The view the app asked for.
    open: Cell<Option<ViewId>>,
    waiting: RefCell<VecDeque<FromHost>>,
    heard: RefCell<Vec<(u32, Value)>>,
}

impl Host {
    /// The one add-on there is has this view.
    fn has(&self, own: &Added) {
        let setup = Setup { contributions: vec![own.contribution.clone()], ..Setup::default() };
        let (id, name) = (own.addon.clone(), own.addon_name.clone());
        let package = Package { id, name, setup, ..Package::default() };
        let own = AddonState { package, is_on: true, ..AddonState::default() };
        self.waiting.borrow_mut().push_back(FromHost::Addons(vec![own]));
    }

    fn now_shows(&self, node: Node) {
        self.content.replace(Blob(encode(&Content::View(node))));
        self.revision.set(self.revision.get() + 1);
        if let Some(view) = self.open.get() {
            self.tells(view);
        }
    }

    fn tells(&self, view: ViewId) {
        let (revision, content) = (self.revision.get(), self.content.borrow().clone());
        self.waiting.borrow_mut().push_back(FromHost::Shown { view, revision, content });
    }
}

/// The app's end of the line to it.
struct Line(Rc<Host>);

impl Link for Line {
    fn send(&self, message: ToHost) {
        match message {
            ToHost::Show { view, .. } => {
                self.0.open.set(Some(view));
                self.0.tells(view);
            }
            ToHost::Act { view, action, value, .. } => {
                self.0.heard.borrow_mut().push((action, value));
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

/// The add-on's own pictures from its folder; every other one is painted.
struct Art {
    folder: PathBuf,
    made: HashMap<Picture, Option<TextureHandle>>,
}

impl Pictures for Art {
    fn picture(&mut self, ctx: &Context, _: &str, picture: &Picture, _: Vec2) -> Shown {
        let folder = &self.folder;
        let made = self.made.entry(picture.clone()).or_insert_with(|| {
            let image = match picture {
                Picture::Asset(path) => read(&folder.join(path))?,
                other => painted(&format!("{other:?}")),
            };
            Some(ctx.load_texture("shot", image, TextureOptions::LINEAR))
        });
        made.as_ref().map_or(Shown::Missing, |own| Shown::Ready(own.id(), own.size_vec2()))
    }
}

fn read(file: &Path) -> Option<ColorImage> {
    let image = image::open(file).ok()?.to_rgba8();
    let size = [usize::try_from(image.width()).ok()?, usize::try_from(image.height()).ok()?];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

/// Two colours into each other, others for every name.
fn painted(name: &str) -> ColorImage {
    let seed = name.bytes().fold(7_u8, |sum, byte| sum.wrapping_mul(31) ^ byte);
    let mut image = ColorImage::filled([64, 36], Color32::BLACK);
    for (at, pixel) in image.pixels.iter_mut().enumerate() {
        let part = u8::try_from(at / 64 * 3).unwrap_or(0);
        *pixel = Color32::from_rgb(seed / 2 + part / 2, 90 - part / 2, 140 - seed / 3 + part / 3);
    }
    image
}

/// The app's own big parts, as plain surfaces.
struct Surfaces;

impl Parts for Surfaces {
    fn clips(&mut self, ui: &mut Ui, clips: &[ClipId], in_one_line: bool) {
        let gap = 12.0;
        let across = columns(ui.available_width(), gap);
        let from = ui.max_rect().min;
        for at in 0..if in_one_line { clips.len().min(across) } else { clips.len() } {
            let step = CLIP + Vec2::splat(gap);
            let place = [at % across, at / across].map(points);
            let rect = Rect::from_min_size(from + vec2(place[0], place[1]) * step, CLIP);
            let shade = 40 + u8::try_from(at % 5 * 9).unwrap_or(0);
            ui.painter().rect_filled(rect, tokens::RADIUS_TILE, Color32::from_rgb(shade, 60, 84));
        }
    }

    fn clips_height(
        &mut self,
        _: &Context,
        clips: &[ClipId],
        in_one_line: bool,
        width: f32,
    ) -> f32 {
        let lines = if in_one_line { 1 } else { clips.len().div_ceil(columns(width, 12.0)) };
        points(lines) * (CLIP.y + 12.0)
    }

    fn player(&mut self, ui: &mut Ui, _: ClipId) {
        ui.painter().rect_filled(ui.max_rect(), tokens::RADIUS_MEDIUM, Color32::BLACK);
    }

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

/// A count of tiles as a factor of points.
fn points(count: usize) -> f32 {
    u16::try_from(count).unwrap_or(u16::MAX).into()
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few columns")]
fn columns(width: f32, gap: f32) -> usize {
    (((width + gap) / (CLIP.x + gap)) as usize).max(1)
}

//! A host, pictures and parts that are played, for the tests of this crate.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, FromHost, ToHost};
use backspin_contract::place::{Content, Contribution, Place};
use backspin_contract::view::{Kind, Node, On, Picture, Shows, TextStyle, Value};
use backspin_contract::{Blob, encode};
use egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions, Ui, Vec2, vec2};
use egui_kittest::Harness;
use ui_theme::test_support;
use ui_theme::theme::{self, tokens};

use crate::{Added, Kept, Link, Painter, Parts, Pictures, Places, Shown};

/// The host's side of the pipe.
#[derive(Clone, Default)]
pub(crate) struct Host {
    pub to_app: Rc<RefCell<VecDeque<FromHost>>>,
    pub said: Rc<RefCell<Vec<ToHost>>>,
}

impl Link for Host {
    fn send(&self, message: ToHost) {
        self.said.borrow_mut().push(message);
    }

    fn receive(&self) -> Option<FromHost> {
        self.to_app.borrow_mut().pop_front()
    }
}

struct NothingKept;

impl Kept for NothingKept {
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn keep(&self, _: &str, _: &[u8]) {}
}

/// Pictures painted here: a slope of two colours for every one but those called `missing`.
#[derive(Default)]
pub(crate) struct Painted(std::collections::HashMap<Picture, TextureHandle>);

impl Pictures for Painted {
    fn picture(&mut self, ctx: &Context, _: &str, picture: &Picture, _: Vec2) -> Shown {
        if matches!(picture, Picture::Asset(name) if name == "missing") {
            return Shown::Missing;
        }
        if matches!(picture, Picture::Asset(name) if name == "loading") {
            return Shown::Loading;
        }
        let seed =
            format!("{picture:?}").bytes().fold(7_u8, |sum, byte| sum.wrapping_mul(31) ^ byte);
        let texture = self.0.entry(picture.clone()).or_insert_with(|| {
            let mut image = ColorImage::filled([64, 36], Color32::BLACK);
            for (at, pixel) in image.pixels.iter_mut().enumerate() {
                let part = u8::try_from(at / 64 * 3).unwrap_or(0);
                *pixel = Color32::from_rgb(
                    seed / 2 + part / 2,
                    90 - part / 2,
                    140 - seed / 3 + part / 3,
                );
            }
            ctx.load_texture("painted", image, TextureOptions::LINEAR)
        });
        Shown::Ready(texture.id(), vec2(64.0, 36.0))
    }
}

/// The app's parts as plain surfaces, and what was put on the wall.
#[derive(Default)]
pub(crate) struct Stage {
    pub wall: Vec<Shows>,
    pub opened: Vec<String>,
    pub is_closed: bool,
}

impl Parts for Stage {
    fn clips(&mut self, ui: &mut Ui, clips: &[ClipId], _: bool) {
        let palette = theme::palette(ui.ctx());
        ui.horizontal(|ui| {
            for _ in clips.iter().take(4) {
                let (rect, _) = ui.allocate_exact_size(vec2(200.0, 112.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, tokens::RADIUS_TILE, palette.field);
            }
        });
    }

    fn clips_height(&mut self, _: &Context, _: &[ClipId], _: bool, _: f32) -> f32 {
        112.0
    }

    fn player(&mut self, ui: &mut Ui, _: ClipId) {
        ui.painter().rect_filled(ui.max_rect(), tokens::RADIUS_MEDIUM, Color32::BLACK);
    }

    fn show_on_wall(&mut self, _: &str, shows: &Shows) {
        self.wall.push(shows.clone());
    }

    fn on_wall(&self, _: &str) -> Option<String> {
        self.wall.last().map(|shows| shows.key.clone())
    }

    fn open_url(&mut self, url: &str) {
        self.opened.push(url.to_owned());
    }

    fn close(&mut self) {
        self.is_closed = true;
    }
}

/// One view of one add-on in a window.
pub(crate) struct Bench {
    pub host: Host,
    pub places: Rc<Places>,
    pub added: Added,
    pub about: About,
    pub pictures: Painted,
    pub stage: Stage,
    revision: u64,
}

impl Bench {
    pub fn new(place: Place) -> Self {
        let host = Host::default();
        let places = Rc::new(Places::new(Box::new(host.clone()), Box::new(NothingKept)));
        let contribution = Contribution::new("view", place, "Sample");
        let added = Added { addon: "sample".into(), addon_name: "Sample".into(), contribution };
        let about = About::None;
        places.show(&added, about.clone());
        let (pictures, stage) = (Painted::default(), Stage::default());
        Self { host, places, added, about, pictures, stage, revision: 0 }
    }

    /// The add-on answers with `node`.
    pub fn show(&mut self, node: Node) {
        self.revision += 1;
        let shown = self.host.said.borrow().iter().find_map(|message| match message {
            ToHost::Show { view, .. } => Some(*view),
            _ => None,
        });
        let view = shown.expect("the view was asked for");
        let content = Blob(encode(&Content::View(node)));
        let message = FromHost::Shown { view, revision: self.revision, content };
        self.host.to_app.borrow_mut().push_back(message);
    }

    /// What the user did since the last call.
    pub fn done(&self) -> Vec<(u32, Value)> {
        let acts = |message: ToHost| match message {
            ToHost::Act { action, value, .. } => Some((action, value)),
            _ => None,
        };
        let (own, kept): (Vec<_>, Vec<_>) = self
            .host
            .said
            .take()
            .into_iter()
            .partition(|message| matches!(message, ToHost::Act { .. }));
        *self.host.said.borrow_mut() = kept;
        own.into_iter().filter_map(acts).collect()
    }

    fn frame(&mut self, ui: &mut Ui) {
        self.places.begin_frame();
        let mut painter =
            Painter { places: &self.places, pictures: &mut self.pictures, parts: &mut self.stage };
        if self.added.contribution.place == Place::Page {
            painter.page(ui, &self.added, &self.about);
        } else {
            painter.view(ui, &self.added, &self.about);
        }
    }

    /// The view with `node` in a window of `size`.
    pub fn harness(
        node: Node,
        place: Place,
        theme: bsp_model::settings::Theme,
        size: Vec2,
    ) -> Harness<'static, Self> {
        let mut bench = Self::new(place);
        bench.show(node);
        let egui_theme = match theme {
            bsp_model::settings::Theme::Light => egui::Theme::Light,
            _ => egui::Theme::Dark,
        };
        let mut harness = Harness::builder()
            .with_size(size)
            .with_theme(egui_theme)
            .with_context_setup(move |ctx: &Context| {
                test_support::install_with(ctx, theme);
                ui_widgets::install(ctx);
            })
            .build_ui_state(|ui, bench: &mut Self| bench.frame(ui), bench);
        harness.run();
        harness
    }
}

pub(crate) fn node(kind: Kind, children: Vec<Node>) -> Node {
    Node { kind, children, ..Node::default() }
}

pub(crate) fn text(style: TextStyle, words: &str) -> Node {
    node(Kind::Text { text: words.into(), style }, Vec::new())
}

pub(crate) fn on(mut node: Node, on: On, action: u32) -> Node {
    node.on.push((on, action));
    node
}

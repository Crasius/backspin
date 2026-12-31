//! A host, pictures and parts that are played, for the tests of this crate.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, AddonState, Cause, FromHost, ToHost};
use backspin_contract::package::{Package, Setup};
use backspin_contract::place::{Content, Contribution, Place};
use backspin_contract::view::{Kind, Node, On, Picture, Reaction, Shows, TextStyle, Value};
use backspin_contract::{Blob, encode};
use egui::{
    Color32, ColorImage, Context, LayerId, Response, TextureHandle, TextureOptions, Ui, Vec2, vec2,
};
use egui_kittest::Harness;
use ui_theme::test_support;

use crate::{Added, Everything, Kept, Link, Order, Own, Painter, Parts, Pictures, Places, Shown};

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

pub(crate) struct NothingKept;

impl Kept for NothingKept {
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn keep(&self, _: &str, _: &[u8]) {}
}

/// Pictures painted here: a sky over two rows of hills, another one for every name but those
/// called `missing` and `loading`.
#[derive(Default)]
pub(crate) struct Painted(std::collections::HashMap<Picture, TextureHandle>);

/// The colours of a sky and of the hills below it.
const SKIES: [[[u8; 3]; 3]; 6] = [
    [[232, 140, 86], [122, 62, 84], [48, 30, 62]],
    [[118, 176, 214], [58, 98, 122], [24, 48, 66]],
    [[214, 122, 160], [96, 56, 128], [38, 28, 74]],
    [[172, 200, 142], [74, 116, 88], [28, 58, 52]],
    [[236, 196, 118], [156, 98, 58], [74, 44, 36]],
    [[128, 134, 206], [70, 66, 138], [30, 30, 72]],
];

#[expect(clippy::cast_precision_loss, reason = "a small picture")]
fn scene(seed: usize) -> ColorImage {
    let [width, height] = [320_usize, 180_usize];
    let [sky, far, near] = SKIES[seed % SKIES.len()];
    let shift = (seed % 97) as f32;
    let hill = |x: usize, steep: f32, wave: f32| {
        let x = x as f32 / width as f32;
        steep * ((x * wave + shift).sin() + 0.5 * (x * wave * 2.7 + 2.0 * shift).sin())
    };
    let mut image = ColorImage::filled([width, height], Color32::BLACK);
    for (at, pixel) in image.pixels_mut().iter_mut().enumerate() {
        let (x, y) = (at % width, (at / width) as f32 / height as f32);
        let ([red, green, blue], light) = if y > 0.76 + hill(x, 0.07, 5.0) {
            (near, 1.0)
        } else if y > 0.55 + hill(x, 0.09, 8.0) {
            (far, 1.0)
        } else {
            (sky, 0.65 + 0.6 * y)
        };
        *pixel = Color32::from_rgb(red, green, blue).gamma_multiply(light).to_opaque();
    }
    image
}

impl Painted {
    fn texture(&mut self, ctx: &Context, picture: &Picture) -> egui::TextureId {
        let sum = |sum: usize, byte: u8| (sum * 31 + usize::from(byte)) % 9_973;
        let seed = format!("{picture:?}").bytes().fold(7, sum);
        let load = || ctx.load_texture("painted", scene(seed), TextureOptions::LINEAR);
        self.0.entry(picture.clone()).or_insert_with(load).id()
    }
}

impl Pictures for Painted {
    fn picture(&mut self, ctx: &Context, _: &str, picture: &Picture, _: Vec2) -> Shown {
        match picture {
            Picture::Asset(name) if name == "missing" => Shown::Missing,
            Picture::Asset(name) if name == "loading" => Shown::Loading,
            _ => Shown::Ready(self.texture(ctx, picture), vec2(320.0, 180.0)),
        }
    }
}

/// What a page does with clips and its wall, written down.
#[derive(Default)]
pub(crate) struct Stage {
    pub wall: Vec<Shows>,
    pub is_closed: bool,
    /// Clips there are none of any more, and those the user selected.
    pub gone: Vec<ClipId>,
    pub picked: Vec<ClipId>,
    /// The clips a click opened, whose menu a right click asked for, and that were dragged.
    pub opened: Vec<ClipId>,
    pub menus: Vec<ClipId>,
    pub carried: Vec<ClipId>,
    /// How they stood in the view last.
    pub order: Order,
}

impl Parts for Stage {
    fn title_of(&self, clip: ClipId) -> Option<String> {
        (!self.gone.contains(&clip)).then(|| format!("Clip {}", clip.0))
    }

    fn touched(&mut self, clip: ClipId, response: &Response, own: Own) {
        if response.clicked() {
            self.opened.push(clip);
        }
        if response.secondary_clicked() && !own.has_menu {
            self.menus.push(clip);
        }
        if response.drag_started() && !own.is_carried {
            self.carried.push(clip);
        }
    }

    fn stand(&mut self, _: egui::Id, order: Order) {
        self.order = order;
    }

    fn is_picked(&self, clip: ClipId) -> bool {
        self.picked.contains(&clip)
    }

    fn show_on_wall(&mut self, _: &str, shows: &Shows) {
        self.wall.push(shows.clone());
    }

    fn on_wall(&self, _: &str) -> Option<String> {
        self.wall.last().map(|shows| shows.key.clone())
    }

    fn everything(&self) -> Option<Everything> {
        let is_shown = self.wall.is_empty();
        let (label, name) = ("All clips".to_owned(), "All clips, 12 clips".to_owned());
        Some(Everything { label, name, count: "12".to_owned(), is_shown, takes_focus: false })
    }

    fn show_everything(&mut self) {
        self.wall.clear();
    }

    fn shown_count(&self) -> String {
        "12 clips".to_owned()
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
    other: Option<Node>,
}

impl Bench {
    pub fn new(place: Place) -> Self {
        let host = Host::default();
        let places = Rc::new(Places::new(Box::new(host.clone()), Box::new(NothingKept)));
        let contribution = Contribution::new("view", place, "Sample");
        let added =
            Added { addon: "sample".into(), addon_name: "Sample".into(), stamp: 0, contribution };
        let about = About::None;
        places.show(&added, about.clone());
        let (pictures, stage) = (Painted::default(), Stage::default());
        Self { host, places, added, about, pictures, stage, revision: 0, other: None }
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
        self.host.to_app.borrow_mut().extend([message, FromHost::Done(view)]);
    }

    /// The add-on is done with what it heard and shows nothing new.
    pub fn is_done(&self) {
        let open = |message: &ToHost| match message {
            ToHost::Show { view, .. } => Some(FromHost::Done(*view)),
            _ => None,
        };
        let done = self.host.said.borrow().iter().find_map(open);
        self.host.to_app.borrow_mut().extend(done);
    }

    /// What the user did since the last call.
    pub fn done(&self) -> Vec<(u32, Value)> {
        self.heard().into_iter().map(|(action, value, _)| (action, value)).collect()
    }

    /// The same with who caused it.
    pub fn heard(&self) -> Vec<(u32, Value, Cause)> {
        let acts = |message: ToHost| match message {
            ToHost::Act { action, value, cause, .. } => Some((action, value, cause)),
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

    /// The add-on `who` shows `node` in the sample's region `name`: another one, or the sample too.
    pub fn beside(&mut self, who: &str, name: &str, node: Node) {
        let addon = |id: &str, contributions: Vec<Contribution>| {
            let setup = Setup { contributions, ..Setup::default() };
            let name = if id == "sample" { "Sample" } else { "Other" };
            let package = Package { id: id.into(), name: name.into(), setup, ..Package::default() };
            AddonState { package, is_on: true, ..AddonState::default() }
        };
        let place = Place::Region(format!("sample/{name}"));
        let beside = Contribution::new("beside", place, "Beside");
        let own = self.added.contribution.clone();
        let addons = if who == "sample" {
            vec![addon("sample", vec![own, beside])]
        } else {
            vec![addon("sample", vec![own]), addon(who, vec![beside])]
        };
        self.host.to_app.borrow_mut().push_back(FromHost::Addons(addons));
        self.other = Some(node);
    }

    /// What stands beside answers as soon as it is asked.
    fn answer_beside(&mut self, ctx: &Context) {
        let asked = self.host.said.borrow().iter().find_map(|message| match message {
            ToHost::Show { view, contribution, .. } if contribution == "beside" => Some(*view),
            _ => None,
        });
        let Some((view, node)) = asked.and_then(|view| Some((view, self.other.take()?))) else {
            return;
        };
        let content = Blob(encode(&Content::View(node)));
        let message = FromHost::Shown { view, revision: 1, content };
        self.host.to_app.borrow_mut().push_back(message);
        ctx.request_repaint();
    }

    fn frame(&mut self, ui: &mut Ui) {
        let ground = ui.visuals().panel_fill;
        ui.ctx().layer_painter(LayerId::background()).rect_filled(
            ui.ctx().content_rect(),
            0,
            ground,
        );
        self.places.begin_frame();
        let mut painter = Painter::new(&self.places, &mut self.pictures, &mut self.stage);
        if self.added.contribution.place == Place::Page {
            painter.page(ui, &self.added, &self.about);
        } else {
            painter.view(ui, &self.added, &self.about);
        }
        if self.added.contribution.place == Place::Rail {
            painter.keys(ui, &self.added, &self.about, ui.available_width());
        }
        self.answer_beside(ui.ctx());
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
            .with_max_steps(64)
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
    node(Kind::text(words, style), Vec::new())
}

pub(crate) fn on(mut node: Node, on: On, action: u32) -> Node {
    node.on.push(Reaction { on, action });
    node
}

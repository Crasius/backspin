//! The add-on host, played: the add-ons a test names, what each of their places shows, and what the
//! app said to them. Its answers arrive with the next frame, as over the pipe.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use backspin_contract::link::{About, AddonState, FromHost, ShownWall, ToHost, Whose};
use backspin_contract::message::ViewId;
use backspin_contract::package::{Package, Setup};
use backspin_contract::place::{Card, Content, Contribution, Place};
use backspin_contract::view::{Picture, Value};
use backspin_contract::{Blob, encode};
use egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions, Vec2, vec2};
use ui_view::{Kept, Link, Pictures, Places, Shown};

type Key = (String, String, About);

#[derive(Default)]
struct Inner {
    to_app: VecDeque<FromHost>,
    done: Vec<Done>,
    shows: HashMap<Key, Content>,
    cards: HashMap<(String, String), Vec<Card>>,
    open: HashMap<Key, ViewId>,
    asks: HashMap<Key, usize>,
    of: HashMap<ViewId, Key>,
    revision: u64,
    wall: Option<ShownWall>,
}

/// What the user did in an add-on.
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    Ran { contribution: String, about: About },
    Acted { contribution: String, about: About, action: u32, value: Value },
}

/// The host's side of the pipe.
#[derive(Clone, Default)]
pub struct Host(Rc<RefCell<Inner>>);

impl Inner {
    fn say(&mut self, view: ViewId, content: &Content) {
        self.revision += 1;
        let content = Blob(encode(content));
        self.to_app.push_back(FromHost::Shown { view, revision: self.revision, content });
    }

    fn answer(&self, key: &Key) -> Option<Content> {
        if let (Some(cards), About::Clips(clips)) =
            (self.cards.get(&(key.0.clone(), key.1.clone())), &key.2)
        {
            let own = cards.iter().filter(|card| clips.contains(&card.clip));
            return Some(Content::Cards(own.cloned().collect()));
        }
        self.shows.get(key).cloned()
    }
}

impl Link for Host {
    fn send(&self, message: ToHost) {
        let mut own = self.0.borrow_mut();
        match message {
            ToHost::Show { view, addon, contribution, about } => {
                let key = (addon, contribution, about);
                own.open.insert(key.clone(), view);
                *own.asks.entry(key.clone()).or_default() += 1;
                own.of.insert(view, key.clone());
                if let Some(content) = own.answer(&key) {
                    own.say(view, &content);
                }
            }
            ToHost::Hide(view) => {
                if let Some(key) = own.of.remove(&view) {
                    own.open.remove(&key);
                }
            }
            ToHost::Wall(wall) => own.wall = Some(*wall),
            ToHost::Run(Whose { contribution, about, .. }) => {
                own.done.push(Done::Ran { contribution, about });
            }
            ToHost::Act { view, action, value, .. } => {
                let (_, contribution, about) = own.of[&view].clone();
                own.done.push(Done::Acted { contribution, about, action, value });
            }
            _ => {}
        }
    }

    fn receive(&self) -> Option<FromHost> {
        self.0.borrow_mut().to_app.pop_front()
    }
}

impl Host {
    /// The places of an app whose add-ons are `addons`, each with what it adds.
    pub fn places(&self, addons: &[(&str, Vec<Contribution>)]) -> Places {
        self.set(addons);
        Places::new(Box::new(self.clone()), Box::new(NothingKept))
    }

    /// The add-ons that are on now.
    pub fn set(&self, addons: &[(&str, Vec<Contribution>)]) {
        let states = addons.iter().map(|(id, contributions)| AddonState {
            package: Package {
                id: (*id).to_owned(),
                name: (*id).to_owned(),
                setup: Setup { contributions: contributions.clone(), ..Setup::default() },
                ..Package::default()
            },
            is_on: true,
            ..AddonState::default()
        });
        self.0.borrow_mut().to_app.push_back(FromHost::Addons(states.collect()));
    }

    /// The user hid a piece of `addon`.
    pub fn hides(&self, places: &Places, addon: &str, piece: &str) {
        let mut addons = places.addons().to_vec();
        for own in addons.iter_mut().filter(|own| own.package.id == addon) {
            own.hidden = vec![piece.to_owned()];
        }
        self.0.borrow_mut().to_app.push_back(FromHost::Addons(addons));
    }

    /// What a place shows from now on.
    pub fn show(&self, addon: &str, contribution: &str, about: About, content: Content) {
        let key = (addon.to_owned(), contribution.to_owned(), about);
        let mut own = self.0.borrow_mut();
        if let Some(&view) = own.open.get(&key) {
            own.say(view, &content);
        }
        own.shows.insert(key, content);
    }

    /// What a card place says of each clip it is asked for.
    pub fn cards(&self, addon: &str, contribution: &str, cards: Vec<Card>) {
        self.0.borrow_mut().cards.insert((addon.to_owned(), contribution.to_owned()), cards);
    }

    /// Whether an answer waits for the next frame.
    pub fn is_waiting(&self) -> bool {
        !self.0.borrow().to_app.is_empty()
    }

    /// Whether the app wants to know what `contribution` shows for `about`.
    pub fn is_asked(&self, contribution: &str, about: &About) -> bool {
        self.0.borrow().open.keys().any(|(_, own, asked)| own == contribution && asked == about)
    }

    /// How often the app asked what `contribution` shows for `about`.
    pub fn asks(&self, contribution: &str, about: &About) -> usize {
        let own = self.0.borrow();
        let of = |(_, own, asked): &Key| own == contribution && asked == about;
        own.asks.iter().filter(|(key, _)| of(key)).map(|(_, count)| count).sum()
    }

    /// What `contribution` is asked about.
    pub fn asked(&self, contribution: &str) -> Option<About> {
        let own = self.0.borrow();
        let mut keys = own.open.keys().filter(|(_, own, _)| own == contribution);
        keys.next().map(|(_, _, about)| about.clone())
    }

    /// The wall as the app told of it last.
    pub fn wall(&self) -> Option<ShownWall> {
        self.0.borrow().wall.clone()
    }

    /// What the user did since the last call.
    pub fn take_done(&self) -> Vec<Done> {
        std::mem::take(&mut self.0.borrow_mut().done)
    }
}

struct NothingKept;

impl Kept for NothingKept {
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn keep(&self, _: &str, _: &[u8]) {}
}

/// A contribution of `id` to `place`, titled `title`, for `game` or for all.
pub fn adds(id: &str, place: Place, title: &str, game: Option<&str>) -> Contribution {
    Contribution { game: game.map(str::to_owned), ..Contribution::new(id, place, title) }
}

/// Pictures painted here, a slope of two colours of their own for each; none for one called
/// `missing`.
#[derive(Default)]
pub struct Painted(HashMap<Picture, TextureHandle>);

impl Painted {
    /// Whether `picture` stood on the screen since the page opened.
    pub fn has(&self, picture: &Picture) -> bool {
        self.0.contains_key(picture)
    }
}

impl Pictures for Painted {
    fn picture(&mut self, ctx: &Context, _: &str, picture: &Picture, _: Vec2) -> Shown {
        if matches!(picture, Picture::Asset(name) if name == "missing") {
            return Shown::Missing;
        }
        let texture = self.0.entry(picture.clone()).or_insert_with(|| {
            let seed = format!("{picture:?}")
                .bytes()
                .fold(7, |sum: u32, byte| sum.wrapping_mul(31).wrapping_add(byte.into()));
            let image = slope([64, 64], seed);
            ctx.load_texture("painted", image, TextureOptions::LINEAR)
        });
        Shown::Ready(texture.id(), vec2(64.0, 64.0))
    }
}

/// A picture of `size` that runs from one colour of `seed` to another.
pub fn slope(size: [usize; 2], seed: u32) -> ColorImage {
    let hue = f32::from(u8::try_from(seed % 251).unwrap()) / 251.0;
    let from = egui::ecolor::Hsva::new(hue, 0.55, 0.75, 1.0);
    let to = egui::ecolor::Hsva::new((hue + 0.12) % 1.0, 0.7, 0.28, 1.0);
    let (from, to) = (Color32::from(from), Color32::from(to));
    let mut image = ColorImage::filled(size, from);
    let last = f32::from(u16::try_from(size[0] + size[1]).unwrap());
    for (at, pixel) in image.pixels_mut().iter_mut().enumerate() {
        let along = u16::try_from(at % size[0] + at / size[0]).unwrap();
        *pixel = from.lerp_to_gamma(to, f32::from(along) / last);
    }
    image
}

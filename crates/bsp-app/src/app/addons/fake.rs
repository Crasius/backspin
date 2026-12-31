//! Stand-ins for the tests: a storage in memory behind [`FakeDial`] (the link without a pipe) and
//! the clips it plays, in files of a test's own ([`Shelf`]). The storage walkthroughs use them
//! instead of a real one.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ui_theme::test_support::wait::Wake;

use backspin_contract::drawing::Drawing;
use backspin_contract::link::AddonState;
use backspin_contract::place::Place;
use backspin_contract::view::{Icon, Kind, Look, Node, Space, TextStyle, Weight};
use bsp_ipc::storage::VERSION;
use bsp_ipc::storage::message::{Action, ClipOffer, FromStorage, ToStorage, Track, Want};
use bsp_media::held::{self, HeldMap, PIECE, STRETCH};

use super::link::{Deliver, Dial, Incoming, Wire};
use super::{Standing, Storage};
use crate::app::host;

/// What the add-on in memory answers to a message.
pub type Answer = Arc<dyn Fn(&ToStorage) -> Vec<FromStorage> + Send + Sync>;

/// The storage `id`, which is on and has a place.
pub fn storage(id: &str, name: &str) -> Storage {
    Storage::of(&addon(id, name, (name, "cloud")).package, Standing::On).unwrap()
}

/// [`storage`] as the host tells it, its page in the settings with a title and an icon.
pub fn addon(id: &str, name: &str, (title, icon): (&str, &str)) -> AddonState {
    let mut addon = host::fake::storage(id, name, true);
    for own in &mut addon.package.setup.contributions {
        if own.place == Place::Settings {
            title.clone_into(&mut own.title);
            own.icon = Some(Icon(icon.to_owned().into()));
        }
    }
    addon
}

/// The network share as `id`, its page named as the shipped one's in every language.
pub fn share(id: &str) -> AddonState {
    let mut share = addon(id, "Network share (NAS)", ("Network (NAS)", "hard_drives"));
    for (tag, title) in [("de", "Netzwerk (NAS)"), ("es", "Red (NAS)")] {
        let words = [("contributions.settings.title".to_owned(), title.to_owned())];
        share.package.translations.insert(tag.to_owned(), words.into());
    }
    share
}

/// What stands on the page of a storage in memory: a stand-in, not a storage's own form.
pub fn stand_in() -> Node {
    let node = |kind| Node { kind, ..Node::default() };
    let with = |kind, children| Node { kind, children, ..Node::default() };
    let field = |placeholder: &str, is_secret| Node {
        look: Box::new(Look { width: Some(300.0), ..Look::default() }),
        ..node(Kind::Field {
            text: String::new(),
            placeholder: placeholder.to_owned(),
            is_secret,
            lines: 1,
            suggestions: Vec::new(),
            takes_focus: false,
            icon: None,
        })
    };
    let button = |label: &str, icon: Option<&str>, weight| {
        let icon = icon.map(|icon| Icon(icon.to_owned().into()));
        node(Kind::Button { label: label.to_owned(), icon, weight, is_busy: false })
    };
    let setting = |label: &str, children| with(Kind::Setting { label: label.to_owned() }, children);
    let upload = button("Upload", Some("export"), Weight::Primary);
    let rows = vec![
        setting("Title", vec![field("The video's title", false)]),
        setting("Secret key", vec![field("The key", true)]),
        setting("Upload this clip", vec![button("Cancel", None, Weight::Normal), upload]),
    ];
    let (text, style) = ("Upload a copy (stand-in)".to_owned(), TextStyle::Lead);
    // The title stands on the very line main's stand-in had it on, for the pictures: a section's
    // tool, whose middle is the head's.
    let title = Node {
        look: Box::new(Look { width: Some(192.0), ..Look::default() }),
        tools: vec![node(Kind::text(text, style))],
        ..node(Kind::Section { title: String::new() })
    };
    let below = node(Kind::Drawing(Drawing::new(1.0, 9.0)));
    let page = with(Kind::Column, [title, below].into_iter().chain(rows).collect());
    Node { look: Box::new(Look { gap: Some(Space::None), ..Look::default() }), ..page }
}

/// The answer of the storage `id` to the greeting.
pub fn hello(id: &str) -> Vec<FromStorage> {
    vec![FromStorage::Welcome { version: VERSION, id: id.to_owned() }]
}

/// The answers of a plain storage `cloud-s3` of `version`: the greeting, and nothing else.
pub fn welcome(version: u32) -> Answer {
    Arc::new(move |message| match message {
        ToStorage::Hello { .. } => {
            vec![FromStorage::Welcome { version, id: "cloud-s3".to_owned() }]
        }
        _ => Vec::new(),
    })
}

/// The add-on in memory's answer to the menu's ask `ask` of `clips`: one message with the offer
/// `offered` gives each clip, in the order asked; a clip it gives none is left out, as an add-on
/// whose offer for it has not come.
pub fn offers(
    ask: u64,
    clips: &[String],
    offered: impl Fn(&str) -> Option<Vec<Action>>,
) -> Vec<FromStorage> {
    let offer = |clip: &String| Some(ClipOffer { clip: clip.clone(), actions: offered(clip)? });
    vec![FromStorage::Actions { ask, offers: clips.iter().filter_map(offer).collect() }]
}

/// The add-on in memory (module doc). Every dial counts; a dial while `down` fails. An
/// `OpenStream` its answers leave open is refused.
pub struct FakeDial {
    pub answer: Answer,
    pub dials: AtomicU32,
    pub down: std::sync::atomic::AtomicBool,
    /// The deliver of the last connection, to end it from the test.
    deliver: Mutex<Option<Arc<Mutex<Deliver>>>>,
    /// Every message the app sent, as its label.
    pub sent: Arc<Mutex<Vec<ToStorage>>>,
    /// The test's wake, told after each dial and each message the app sent (from a link's thread).
    woken: Arc<Mutex<Option<Wake>>>,
}

impl FakeDial {
    pub fn new(answer: Answer) -> Arc<Self> {
        Arc::new(Self {
            answer,
            dials: AtomicU32::new(0),
            down: std::sync::atomic::AtomicBool::new(false),
            deliver: Mutex::new(None),
            sent: Arc::default(),
            woken: Arc::default(),
        })
    }

    /// Wakes the test after each dial and each message the app sends.
    pub fn set_wake(&self, wake: Wake) {
        *self.woken.lock().unwrap_or_else(PoisonError::into_inner) = Some(wake);
    }

    fn woke(&self) {
        let wake = self.woken.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    /// The add-on ends: its connection closes.
    pub fn kill(&self) {
        let deliver = self.deliver.lock().unwrap().take();
        if let Some(deliver) = deliver {
            (deliver.lock().unwrap())(Incoming::Gone("killed".into()));
        }
    }

    /// Pushes `message` as the add-on would.
    pub fn push(&self, message: FromStorage) {
        let deliver = self.deliver.lock().unwrap().clone();
        if let Some(deliver) = deliver {
            (deliver.lock().unwrap())(Incoming::Message(message));
        }
    }

    pub fn sent(&self) -> Vec<ToStorage> {
        self.sent.lock().unwrap().clone()
    }
}

struct FakeWire {
    answer: Answer,
    deliver: Arc<Mutex<Deliver>>,
    sent: Arc<Mutex<Vec<ToStorage>>>,
    woken: Arc<Mutex<Option<Wake>>>,
}

impl Wire for FakeWire {
    fn send(&self, message: &ToStorage) -> Result<(), String> {
        self.sent.lock().unwrap_or_else(PoisonError::into_inner).push(message.clone());
        let mut replies = (self.answer)(message);
        if let (ToStorage::OpenStream { stream, .. }, true) = (message, replies.is_empty()) {
            // As every add-on does: a silent one would leave the opener waiting on a clock that
            // stands.
            let sentence = "This stand-in serves no clip.".to_owned();
            replies.push(FromStorage::StreamFailed { stream: *stream, sentence, retry: false });
        }
        for reply in replies {
            (self.deliver.lock().unwrap_or_else(PoisonError::into_inner))(Incoming::Message(reply));
        }
        let wake = self.woken.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(wake) = wake {
            wake();
        }
        Ok(())
    }
}

impl Dial for FakeDial {
    fn dial(&self, _storage: &Storage, deliver: Deliver) -> Result<Box<dyn Wire>, bsp_i18n::Kept> {
        self.dials.fetch_add(1, Ordering::SeqCst);
        self.woke();
        if self.down.load(Ordering::SeqCst) {
            return Err("It could not be reached.".into());
        }
        let deliver = Arc::new(Mutex::new(deliver));
        *self.deliver.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&deliver));
        Ok(Box::new(FakeWire {
            answer: Arc::clone(&self.answer),
            deliver,
            sent: Arc::clone(&self.sent),
            woken: Arc::clone(&self.woken),
        }))
    }
}

/// How the parts of a track come once its reader asks.
#[derive(Clone)]
pub enum Serve {
    /// All of it is here.
    Held,
    /// Only what a read waits for, at once.
    Asked,
    /// What a read waits for, from far away: this gets the message that says it is here, and the
    /// test hands it on ([`FakeDial::push`]).
    Late(Arc<dyn Fn(FromStorage) + Send + Sync>),
}

/// One track of a clip as a storage brings it: its bytes lie in files in a folder of its own, and
/// what the reader is told is here follows [`Serve`].
pub struct Shelf {
    track: Track,
    serve: Serve,
    held: Mutex<HeldMap>,
}

impl Shelf {
    /// `bytes` and their stored layout, in `folder`.
    pub fn new(folder: &Path, bytes: &[u8], layout: Option<&[u8]>, serve: Serve) -> Self {
        std::fs::create_dir_all(folder).unwrap();
        let mut held = HeldMap::none((u64::try_from(bytes.len()).unwrap(), PIECE, STRETCH));
        for (stretch, part) in (0_u64..).zip(bytes.chunks(usize::try_from(STRETCH).unwrap())) {
            std::fs::write(folder.join(held::file_name(stretch, 1)), part).unwrap();
        }
        held.files.fill(1);
        let layout = layout.map(|layout| {
            let path = folder.join("layout");
            std::fs::write(&path, layout).unwrap();
            path.to_string_lossy().into_owned()
        });
        let (len, identity) = (held.len, "\"etag\"".to_owned());
        let folder = folder.to_string_lossy().into_owned();
        Self { track: Track { len, identity, folder, layout }, serve, held: Mutex::new(held) }
    }

    pub fn track(&self) -> Track {
        self.track.clone()
    }

    /// The map of the track with its first `pieces` pieces.
    pub fn map(&self, pieces: u64) -> Vec<u8> {
        let mut map = self.held.lock().unwrap().clone();
        for piece in 0..pieces.min(map.len.div_ceil(map.piece)) {
            held::set(&mut map.bits, piece);
        }
        map.shown.clone_from(&map.bits);
        map.encode()
    }

    /// What the storage says to the reader of track `track` of `stream`, who wants `want`.
    pub fn told(&self, (stream, track): (u32, u32), want: Want) -> Option<FromStorage> {
        let Want::Waits { offset, len } = want else { return None };
        if matches!(self.serve, Serve::Held) {
            return Some(FromStorage::Held { stream, track, map: self.map(u64::MAX) });
        }
        let mut held = self.held.lock().unwrap();
        for piece in offset / PIECE..=(offset + len - 1).min(held.len - 1) / PIECE {
            held::set(&mut held.bits, piece);
        }
        held.version += 1;
        drop(held);
        let told = FromStorage::Held { stream, track, map: self.map(0) };
        match &self.serve {
            Serve::Late(far) => {
                far(told);
                None
            }
            _ => Some(told),
        }
    }
}

//! Stand-ins for the tests: a storage in memory behind [`FakeDial`] (the link without a pipe) and a
//! data pipe server over bytes in memory ([`serve_track`]). The storage walkthroughs use them
//! instead of a real one.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use ui_theme::test_support::wait::Wake;

use backspin_contract::drawing::Drawing;
use backspin_contract::link::AddonState;
use backspin_contract::place::Place;
use backspin_contract::view::{Icon, Kind, Look, Node, Space, TextStyle, Weight};
use bsp_ipc::data;
use bsp_ipc::held::HeldMap;
use bsp_ipc::storage::VERSION;
use bsp_ipc::storage::block::{BLOCK, BLOCK_LEN, BlockStatus};
use bsp_ipc::storage::message::{Action, ClipOffer, FromStorage, ToStorage};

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

/// How a test's data pipe answers.
#[derive(Clone)]
pub enum Serve {
    Blocks,
    /// Answers each request once this returned, called on the pipe's thread, as a block fetched
    /// from far away.
    After(Arc<dyn Fn() + Send + Sync>),
    /// Reads the first request, calls this and never answers.
    Hang(Arc<dyn Fn() + Send + Sync>),
}

static PIPES: AtomicU64 = AtomicU64::new(0);

/// A fresh data pipe name for this process.
pub fn pipe_name(tag: &str) -> String {
    let n = PIPES.fetch_add(1, Ordering::Relaxed);
    format!(r"\\.\pipe\Backspin-AddonTest.{tag}.{}.{n}", std::process::id())
}

/// Serves `bytes` in blocks on the new data pipe `name` from a thread of its own, until the app
/// closes its end.
pub fn serve_track(name: &str, bytes: Arc<[u8]>, serve: Serve) {
    let pipe = data::listen(name).unwrap();
    std::thread::spawn(move || {
        if data::accept(&pipe).is_err() {
            return;
        }
        let mut pipe = pipe;
        while let Ok(request) = data::read_request(&mut pipe) {
            if let Serve::Hang(asked) = &serve {
                asked();
                // Holds the pipe open and never answers, until the app cancels and closes.
                let mut rest = [0_u8; 1];
                let _closed = std::io::Read::read(&mut pipe, &mut rest);
                return;
            }
            if let Serve::After(come) = &serve {
                come();
            }
            let start = usize::try_from(request.block * BLOCK).unwrap_or(usize::MAX);
            let block = bytes.get(start..).map(|rest| &rest[..rest.len().min(BLOCK_LEN)]);
            let written = match block {
                Some(block) if !block.is_empty() => {
                    data::write_answer(&mut pipe, BlockStatus::Ok, block)
                }
                _ => data::write_answer(&mut pipe, BlockStatus::Refused, b""),
            };
            if written.is_err() {
                return;
            }
        }
    });
}

/// Serves the map of what the add-on holds on the new data pipe `name` from a thread of its own:
/// each request's version goes to `asked`, and the next of `maps` answers it. Ends with either.
pub fn serve_maps(name: &str, asked: Sender<u64>, maps: Receiver<HeldMap>) {
    let mut pipe = data::listen(name).unwrap();
    std::thread::spawn(move || {
        if data::accept(&pipe).is_err() {
            return;
        }
        while let Ok(request) = data::read_request(&mut pipe) {
            if asked.send(request.block).is_err() {
                return;
            }
            let Ok(map) = maps.recv() else { return };
            if data::write_answer(&mut pipe, BlockStatus::Ok, &map.encode()).is_err() {
                return;
            }
        }
    });
}

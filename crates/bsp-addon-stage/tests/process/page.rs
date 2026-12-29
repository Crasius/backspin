//! What a test knows of the add-on at a moment ([`Board`]), and the page read as main's own model of
//! it ([`Model`]): from the words the user reads there, from what the add-on keeps of the account
//! and from how its storage goes.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use backspin_contract::Blob;
use backspin_contract::link::AddonState;
use backspin_contract::storage::{Bringing, Doing, Line, Rules, Speed as Tested, StorageState};
use backspin_contract::view::{Kind, Node, On, Tone};
use bsp_ipc::storage::message::FromStorage;
use serde::Deserialize;

/// Where the user stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    Out,
    /// The sign-in is open in the browser.
    Browser,
    /// Signed in; the account has not been read yet.
    Unread,
    NoPlan,
    Running {
        used: u64,
        limit: u64,
        room: Room,
    },
    /// The plan ended; whether the page names a day, and whether that is over.
    Ended {
        until: Option<()>,
        is_due: bool,
    },
}

/// Whether the clips fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Fits,
    Full,
    /// Only uploads that never finished hold the space.
    Held,
}

/// The line of the Uploads card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    UpToDate,
    Partly,
    /// Something holds it, and why.
    Held(String),
    Paused,
    Stopped(String),
    Other(Doing),
}

/// The Uploads card.
#[derive(Clone, Debug, PartialEq)]
pub struct Overview {
    pub state: State,
    /// The clips on their way.
    pub going: Vec<String>,
    pub queued: Option<u32>,
    pub stored: Option<u32>,
    pub run: Option<backspin_contract::storage::Upload>,
    pub details: Option<backspin_contract::storage::Details>,
    pub failed: Option<backspin_contract::storage::Failed>,
    pub tries: u32,
}

/// The page (module doc).
#[derive(Clone, Debug)]
pub struct Model {
    pub stand: Stand,
    pub email: Option<String>,
    pub note: Option<String>,
    pub trouble: Option<String>,
    pub overview: Overview,
    pub speed: Tested,
    pub missing: u32,
    pub adding: Option<Bringing>,
    /// How many clips the user's last ask brought.
    pub added: Option<u32>,
    pub not_added: Option<String>,
    pub is_searching: bool,
    pub can_share: bool,
    pub is_paused: bool,
    pub chosen: Chosen,
}

/// The rules and the line, as the add-on keeps them.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Chosen {
    pub rules: Rules,
    pub line: Line,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Known {
    seen: Option<Seen>,
}

#[derive(Clone, Debug, Deserialize)]
struct Seen {
    account: Account,
    storage: Space,
}

#[derive(Clone, Debug, Deserialize)]
struct Account {
    email: String,
    plan: Option<Plan>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    #[serde(default)]
    can_share: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Space {
    used_bytes: u64,
    limit_bytes: Option<u64>,
}

/// Everything that came so far.
#[derive(Default)]
pub struct Now {
    /// The page, its revision, and what the add-on keeps.
    pub page: Option<Node>,
    pub revision: u64,
    pub known: Option<Blob>,
    pub chosen: Option<Blob>,
    pub storage: StorageState,
    /// The add-on said where its clips go.
    pub is_placed: bool,
    pub addon: AddonState,
    /// What the storage told the app and no test took yet.
    pub said: VecDeque<FromStorage>,
    /// What the app was asked to say and to copy.
    pub told: VecDeque<String>,
    pub copied: VecDeque<String>,
    /// What an open menu holds, by its view.
    pub menus: Vec<(u64, u64, Vec<backspin_contract::view::MenuEntry>)>,
    /// The clips the add-on heard had changed.
    pub changed_clips: Vec<backspin_contract::clip::ClipId>,
    /// What the card the test watches said each time, `None` when it said nothing.
    pub badges: VecDeque<Option<String>>,
    /// The highest view that answered.
    pub answered: u64,
    /// Why the connection to the storage ended.
    pub is_gone: bool,
}

impl Now {
    /// The page as main's model has it; `None` before it was drawn.
    pub fn model(&self) -> Option<Model> {
        let page = self.page.as_ref()?;
        let known: Known = read(self.known.as_ref()).unwrap_or_default();
        let words = Words::of(page);
        let seen = known.seen;
        let stand = words.stand(seen.as_ref());
        let is_in = !matches!(stand, Stand::Out | Stand::Browser);
        let seen = seen.filter(|_| is_in);
        let own = &self.storage;
        let brought = own.brought.clone().unwrap_or_default();
        let is_searching =
            words.has_button("Add to library") && words.has("Adding your clips to this library");
        Some(Model {
            stand,
            email: seen.as_ref().map(|seen| seen.account.email.clone()),
            note: words.note(),
            trouble: words.trouble(),
            overview: overview(own),
            speed: own.speed.clone(),
            missing: own.missing,
            adding: own.bringing,
            added: words.starts_or_has("added to this library.").then_some(brought.clips),
            not_added: Some(brought.because).filter(|why| !why.is_empty()),
            is_searching,
            can_share: seen.and_then(|seen| Some(seen.account.plan?.can_share)).unwrap_or(false),
            is_paused: own.is_paused,
            chosen: read(self.chosen.as_ref()).unwrap_or_default(),
        })
    }

    /// The action of the page's `label`.
    pub fn action(&self, label: &str) -> Option<u32> {
        fn find(node: &Node, label: &str) -> Option<u32> {
            let is_it = match &node.kind {
                Kind::Button { label: own, .. } => own == label || node.look.name == label,
                Kind::Setting { label: own } if own == label => {
                    return node.children.iter().find_map(|child| child.action(On::Change));
                }
                _ => false,
            };
            let own = is_it.then(|| node.action(On::Click)).flatten();
            own.or_else(|| node.children.iter().chain(&node.tools).find_map(|own| find(own, label)))
        }
        find(self.page.as_ref()?, label)
    }

    /// What the page does when somebody comes to it.
    pub fn arrival(&self) -> Option<u32> {
        fn find(node: &Node) -> Option<u32> {
            node.action(On::Arrive).or_else(|| node.children.iter().find_map(find))
        }
        find(self.page.as_ref()?)
    }
}

pub fn read<T: serde::de::DeserializeOwned>(kept: Option<&Blob>) -> Option<T> {
    kept.map(|own| backspin_contract::decode(&own.0).expect("the add-on's own value reads"))
}

fn overview(own: &StorageState) -> Overview {
    let why = || own.because.clone();
    let state = match own.doing {
        Doing::UpToDate => State::UpToDate,
        Doing::Partly => State::Partly,
        Doing::Held => State::Held(why()),
        Doing::Paused => State::Paused,
        Doing::Stopped => State::Stopped(why()),
        other => State::Other(other),
    };
    Overview {
        state,
        going: own.going.iter().map(|clip| format!("{:032x}", clip.0)).collect(),
        queued: own.waiting,
        stored: own.stored,
        run: own.run,
        details: own.details,
        failed: own.failed.clone(),
        tries: own.tries,
    }
}

/// The words of the page: its texts with their tones, and its buttons.
struct Words {
    texts: Vec<(String, Tone, bool)>,
    buttons: Vec<String>,
}

const TROUBLE: &str = "Backspin Cloud did not answer: ";
/// The notes the page can have on how a sign-in ended, by their beginnings, in the languages of
/// these tests.
const NOTES: [&str; 6] = [
    "The sign-in was cancelled.",
    "Nobody came back",
    "Your sign-in ended.",
    "The sign-in did not start",
    "Your browser did not open",
    "Deine Anmeldung ist abgelaufen.",
];

impl Words {
    fn of(page: &Node) -> Self {
        fn walk(node: &Node, own: &mut Words) {
            let mut text = |text: &str| {
                let has_button = !node.children.is_empty();
                own.texts.push((text.to_owned(), node.look.tone, has_button));
            };
            match &node.kind {
                Kind::Message { text: own } => text(own),
                Kind::Setting { label } => {
                    text(label);
                    text(&node.look.hint);
                }
                Kind::Button { label, .. } => own.buttons.push(label.clone()),
                _ => {}
            }
            for child in node.children.iter().chain(&node.tools) {
                walk(child, own);
            }
        }
        let mut own = Self { texts: Vec::new(), buttons: Vec::new() };
        walk(page, &mut own);
        own
    }

    fn has(&self, text: &str) -> bool {
        self.texts.iter().any(|(own, ..)| own == text)
    }

    fn starts_or_has(&self, part: &str) -> bool {
        self.texts.iter().any(|(own, ..)| own.contains(part))
            || self.has("No clip was missing in this library.")
    }

    fn has_button(&self, label: &str) -> bool {
        self.buttons.iter().any(|own| own == label)
    }

    fn note(&self) -> Option<String> {
        let is_note = |text: &str| NOTES.iter().any(|note| text.starts_with(note));
        self.texts.iter().map(|(own, ..)| own).find(|own| is_note(own)).cloned()
    }

    fn trouble(&self) -> Option<String> {
        let said = self.texts.iter().find_map(|(own, ..)| own.strip_prefix(TROUBLE))?;
        Some(said.trim_end_matches(". Backspin tries again by itself.").to_owned())
    }

    fn stand(&self, seen: Option<&Seen>) -> Stand {
        let starts = |part: &str| self.texts.iter().any(|(own, ..)| own.starts_with(part));
        if self.has_button("Open again") {
            return Stand::Browser;
        }
        if starts("Your plan ended.") {
            let until = starts("Your plan ended. Your clips play until").then_some(());
            return Stand::Ended { until, is_due: starts("Your plan ended. Your clips in") };
        }
        if self.has("Signed in. No plan yet.") {
            return Stand::NoPlan;
        }
        match seen {
            Some(seen) if self.has("Storage") => Stand::Running {
                used: seen.storage.used_bytes,
                limit: seen.storage.limit_bytes.unwrap_or(0),
                room: if self.has("Your storage is full. New clips stay on this PC.") {
                    Room::Full
                } else if starts("Uploads that never finished hold the space") {
                    Room::Held
                } else {
                    Room::Fits
                },
            },
            _ if self.has_button("Get started") || self.has_button("Loslegen") => Stand::Out,
            _ if self.has("Signed in") || starts("Your plan is loading") => Stand::Unread,
            // Signed out in another language than English.
            _ => Stand::Out,
        }
    }
}

/// What came so far, and who waits for more.
#[derive(Clone, Default)]
pub struct Board(Arc<(Mutex<Now>, Condvar)>);

impl Board {
    pub fn now(&self) -> MutexGuard<'_, Now> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set<T>(&self, change: impl FnOnce(&mut Now) -> T) -> T {
        let changed = change(&mut self.now());
        self.0.1.notify_all();
        changed
    }

    /// Blocks until `pick` finds something, looking after everything that comes.
    pub fn until<T>(&self, what: &str, mut pick: impl FnMut(&mut Now) -> Option<T>) -> T {
        // A test that hangs says what never came.
        eprintln!("waits for: {what}");
        let mut now = self.now();
        loop {
            if let Some(found) = pick(&mut now) {
                return found;
            }
            now = self.0.1.wait(now).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

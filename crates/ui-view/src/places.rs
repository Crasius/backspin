//! The places of the app: who adds something to one, and what it shows there.
//!
//! A page of the app asks in the frame it draws, and what is there comes back at once:
//!
//! ```ignore
//! for added in places.at(&Place::PlayerPanel, Some(&clip.game)) {
//!     if let Some(Content::View(node)) = places.show(added, About::Clip(clip.id)) {
//!         draw(ui, places, added, node);
//!     }
//! }
//! ```
//!
//! - **Asking is showing.** The first [`Places::show`] of a view tells the host to show it; a
//!   view nobody asked for in [`KEEP_FRAMES`] frames is hidden again. No page opens or closes
//!   anything.
//! - **Nothing waits.** The content is the last one the add-on sent; until the first one comes
//!   it is what was kept from an earlier run ([`Kept`]), or nothing. When one arrives the app is
//!   asked to repaint.
//! - The pipe is behind [`Link`], so a test plays the host.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use backspin_contract::decode;
use backspin_contract::link::{About, AddonState, FromHost, JobState, ToHost};
use backspin_contract::message::ViewId;
use backspin_contract::op::{Fault, Op};
use backspin_contract::place::{Content, Contribution, Place};
use backspin_contract::view::Value;

/// How many frames a view stays open that nobody asks for: scrolling back and forth over an edge
/// must not close and open it.
const KEEP_FRAMES: u64 = 90;

/// The way to the host.
pub trait Link {
    /// Queues a message; it never waits.
    fn send(&self, message: ToHost);
    /// The next message from the host, if one is there.
    fn receive(&self) -> Option<FromHost>;
}

/// What views showed when the app ran last, so the first frame is whole.
pub trait Kept {
    fn load(&self, key: &str) -> Option<Vec<u8>>;
    fn keep(&self, key: &str, content: &[u8]);
}

/// Something an add-on adds, with whose it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Added {
    pub addon: String,
    pub addon_name: String,
    pub contribution: Contribution,
}

/// Something only the app can do, asked by an add-on; [`Places::answer`] ends it.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub ask: u64,
    pub addon: String,
    pub op: Op,
}

struct Open {
    view: ViewId,
    asked_in: u64,
    revision: u64,
    content: Option<Rc<Content>>,
}

type Key = (String, String, About);

/// The places of the app. It belongs to the frame's thread.
pub struct Places {
    link: Box<dyn Link>,
    kept: Box<dyn Kept>,
    frame: Cell<u64>,
    views: Cell<u64>,
    added: RefCell<Vec<Rc<Added>>>,
    addons: RefCell<Rc<Vec<AddonState>>>,
    open: RefCell<HashMap<Key, Open>>,
    keys: RefCell<HashMap<ViewId, Key>>,
    asked: RefCell<Vec<Asked>>,
    cancelled: RefCell<Vec<u64>>,
    jobs: RefCell<Vec<JobState>>,
    failed: RefCell<Vec<(String, String)>>,
    /// What the user hid, by `<add-on>/<contribution>`.
    hidden: RefCell<Vec<String>>,
}

impl Places {
    pub fn new(link: Box<dyn Link>, kept: Box<dyn Kept>) -> Self {
        Self {
            link,
            kept,
            frame: Cell::new(0),
            views: Cell::new(0),
            added: RefCell::default(),
            addons: RefCell::default(),
            open: RefCell::default(),
            keys: RefCell::default(),
            asked: RefCell::default(),
            cancelled: RefCell::default(),
            jobs: RefCell::default(),
            failed: RefCell::default(),
            hidden: RefCell::default(),
        }
    }

    /// Starts a frame: takes what the host sent and hides what nobody asked for any more. Says
    /// whether something changed that is on the screen.
    pub fn begin_frame(&self) -> bool {
        let frame = self.frame.get() + 1;
        self.frame.set(frame);
        let mut changed = false;
        while let Some(message) = self.link.receive() {
            changed |= self.take(message);
        }
        let old: Vec<Key> = {
            let open = self.open.borrow();
            let old = open.iter().filter(|(_, open)| open.asked_in + KEEP_FRAMES < frame);
            old.map(|(key, _)| key.clone()).collect()
        };
        for key in old {
            self.close(&key);
        }
        changed
    }

    fn close(&self, key: &Key) {
        if let Some(open) = self.open.borrow_mut().remove(key) {
            self.keys.borrow_mut().remove(&open.view);
            self.link.send(ToHost::Hide(open.view));
        }
    }

    fn take(&self, message: FromHost) -> bool {
        match message {
            FromHost::Welcome { addons, .. } => {
                // A new host knows none of our views: each is shown to it again.
                self.set_addons(addons);
                self.show_again();
            }
            FromHost::Addons(addons) => self.set_addons(addons),
            FromHost::Shown { view, revision, content } => {
                return self.shown(view, revision, &content.0);
            }
            FromHost::Resting(_) | FromHost::Log { .. } => return false,
            FromHost::Ask { ask, addon, op } => {
                self.asked.borrow_mut().push(Asked { ask, addon, op });
            }
            FromHost::CancelAsk(ask) => self.cancelled.borrow_mut().push(ask),
            FromHost::Jobs(jobs) => *self.jobs.borrow_mut() = jobs,
            FromHost::Failed { addon, text, .. } => self.failed.borrow_mut().push((addon, text)),
        }
        true
    }

    fn set_addons(&self, addons: Vec<AddonState>) {
        let mut added: Vec<Rc<Added>> = Vec::new();
        for addon in addons.iter().filter(|addon| addon.is_on) {
            let all = addon.package.setup.contributions.iter();
            added.extend(all.map(|contribution| {
                Rc::new(Added {
                    addon: addon.package.id.clone(),
                    addon_name: addon.package.name.clone(),
                    contribution: contribution.clone(),
                })
            }));
        }
        added.sort_by_key(|added| added.contribution.order);
        // A view of an add-on that is off is gone at once.
        let is_off = |key: &&Key| !addons.iter().any(|addon| addon.is_on && addon.package.id == key.0);
        let gone: Vec<Key> = self.open.borrow().keys().filter(is_off).cloned().collect();
        for key in gone {
            self.close(&key);
        }
        *self.added.borrow_mut() = added;
        *self.addons.borrow_mut() = Rc::new(addons);
    }

    fn show_again(&self) {
        for ((addon, contribution, about), open) in self.open.borrow_mut().iter_mut() {
            open.revision = 0;
            self.link.send(ToHost::Show {
                view: open.view,
                addon: addon.clone(),
                contribution: contribution.clone(),
                about: about.clone(),
            });
        }
    }

    fn shown(&self, view: ViewId, revision: u64, bytes: &[u8]) -> bool {
        let keys = self.keys.borrow();
        let Some(key) = keys.get(&view) else { return false };
        let mut open = self.open.borrow_mut();
        let Some(open) = open.get_mut(key) else { return false };
        // As before, with newer actions.
        if bytes.is_empty() {
            open.revision = revision;
            return false;
        }
        let content = match decode::<Content>(bytes) {
            Ok(content) => content,
            Err(error) => {
                tracing::warn!(addon = key.0, contribution = key.1, %error, "a view does not read");
                return false;
            }
        };
        open.revision = revision;
        open.content = Some(Rc::new(content));
        if let Some(name) = kept_name(key) {
            self.kept.keep(&name, bytes);
        }
        true
    }

    /// Who adds something to a place, in order; with a game, those for that game or for all.
    pub fn at(&self, place: &Place, game: Option<&str>) -> Vec<Rc<Added>> {
        let hidden = self.hidden.borrow();
        let fits = |added: &&Rc<Added>| {
            let own = &added.contribution;
            own.place == *place
                && own.game.as_deref().is_none_or(|own| Some(own) == game)
                && !hidden.contains(&format!("{}/{}", added.addon, own.id))
        };
        self.added.borrow().iter().filter(fits).cloned().collect()
    }

    /// What a contribution shows for a subject: its last content, or nothing yet.
    pub fn show(&self, added: &Added, about: About) -> Option<Rc<Content>> {
        let key = (added.addon.clone(), added.contribution.id.clone(), about);
        self.show_key(key)
    }

    /// What an open sheet shows.
    pub fn show_sheet(&self, addon: &str, id: &str) -> Option<Rc<Content>> {
        self.show_key((addon.to_owned(), id.to_owned(), About::None))
    }

    fn show_key(&self, key: Key) -> Option<Rc<Content>> {
        let mut all = self.open.borrow_mut();
        if let Some(open) = all.get_mut(&key) {
            open.asked_in = self.frame.get();
            return open.content.clone();
        }
        self.views.set(self.views.get() + 1);
        let view = ViewId(self.views.get());
        let (addon, contribution, about) = key.clone();
        self.link.send(ToHost::Show { view, addon, contribution, about });
        let kept = kept_name(&key).and_then(|name| self.kept.load(&name));
        let content = kept.and_then(|bytes| decode(&bytes).ok()).map(Rc::new);
        self.keys.borrow_mut().insert(view, key.clone());
        let open = Open { view, asked_in: self.frame.get(), revision: 0, content: content.clone() };
        all.insert(key, open);
        content
    }

    /// The user did something in a view that [`Places::show`] gave.
    pub fn act(&self, added: &Added, about: &About, action: u32, value: Value) {
        let key = (added.addon.clone(), added.contribution.id.clone(), about.clone());
        self.act_key(&key, action, value);
    }

    pub fn act_in_sheet(&self, addon: &str, id: &str, action: u32, value: Value) {
        self.act_key(&(addon.to_owned(), id.to_owned(), About::None), action, value);
    }

    fn act_key(&self, key: &Key, action: u32, value: Value) {
        let open = self.open.borrow();
        let Some(open) = open.get(key) else { return };
        // What was kept from an earlier run has no actions until the add-on has answered.
        if open.revision > 0 {
            self.link.send(ToHost::Act { view: open.view, revision: open.revision, action, value });
        }
    }

    /// Picks a contribution that runs: a menu entry, a command, a tool.
    pub fn run(&self, added: &Added, about: About) {
        let (addon, contribution) = (added.addon.clone(), added.contribution.id.clone());
        self.link.send(ToHost::Run { addon, contribution, about });
    }

    /// Any other message to the host: a switch, a setting, an answer.
    pub fn send(&self, message: ToHost) {
        self.link.send(message);
    }

    /// What add-ons asked the app to do since the last call.
    pub fn take_asked(&self) -> Vec<Asked> {
        self.asked.take()
    }

    /// The asks add-ons no longer wait for.
    pub fn take_cancelled(&self) -> Vec<u64> {
        self.cancelled.take()
    }

    pub fn answer(&self, ask: u64, result: Result<Vec<u8>, Fault>) {
        self.link.send(ToHost::Answer { ask, result: result.map(backspin_contract::Blob) });
    }

    /// What did not work since the last call: the add-on's name, and the line for the user.
    pub fn take_failed(&self) -> Vec<(String, String)> {
        self.failed.take()
    }

    pub fn jobs(&self) -> Vec<JobState> {
        self.jobs.borrow().clone()
    }

    pub fn addons(&self) -> Rc<Vec<AddonState>> {
        Rc::clone(&self.addons.borrow())
    }

    /// What the user hid, by `<add-on>/<contribution>`.
    pub fn set_hidden(&self, hidden: Vec<String>) {
        *self.hidden.borrow_mut() = hidden;
    }
}

/// Under which name a view is kept for the next start: those of the first frame that are not
/// about one clip or a stretch of frames.
fn kept_name((addon, contribution, about): &Key) -> Option<String> {
    let about = match about {
        About::None => String::new(),
        About::Game(game) | About::Library(game) => game.clone(),
        About::Clip(_)
        | About::Clips(_)
        | About::Shown(_)
        | About::Wall { .. }
        | About::Frames { .. }
        | About::Own(_) => return None,
    };
    (!contribution.starts_with("sheet:")).then(|| format!("{addon}/{contribution}/{about}"))
}

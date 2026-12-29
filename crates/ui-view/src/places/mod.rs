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
//!   anything. A clip's menu that opens again before that is asked for again: the add-on hears of
//!   every opening, and what it said last stands meanwhile.
//! - **Nothing waits.** The content is the last one the add-on sent; until the first one comes
//!   it is what was kept from an earlier run ([`Kept`]), or nothing. When one arrives the app is
//!   asked to repaint.
//! - **Revisions.** An empty `Shown` says "as the revision before". It counts only on exactly that
//!   one; after a gap, or after content that does not read, the whole of it is asked for again, and
//!   until it comes the last content stands without answering.
//! - **One frame of a layer is one view**, whichever frame it is: while the pointer scrubs, the same
//!   view is asked for the newest one, the host passes over the frames nobody waits for any more,
//!   and what came last stands until the next is there; so it is while the user changes how the
//!   layer looks. A view not asked for in the frame before starts empty: what it holds is another
//!   moment's.
//! - **What the user switches is shown at once** ([`Places::switch`], [`Places::allow`],
//!   [`Places::save_settings`]) and stands until the host's own list says otherwise. A list the
//!   host sent before it heard of a switch does not turn it back ([`Places::set_addons`]).
//! - **A new host is a new beginning.** What the one before asked, and the jobs it ran, end with it
//!   ([`Places::take_host_gone`]); an answer to one of its questions goes nowhere.
//! - **A frame takes a bounded part** of what the host sent ([`MOST_MESSAGES`], [`MOST_BYTES`]);
//!   the rest is there in the next one.
//! - A view that is too large is not shown ([`crate::limits`]), and one that was kept is thrown
//!   away.
//! - **Where something was picked is kept** until the next pick ([`Places::picked_at`]): a small
//!   dialog the add-on opens for it comes some frames later and stands there.
//! - The pipe is behind [`Link`], so a test plays the host.

mod edge;
mod open;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, AddonState, FromHost, JobState, ToHost};
use backspin_contract::message::ViewId;
use backspin_contract::op::Fault;
use backspin_contract::package::{Permission, SettingValue, SettingValues};
use backspin_contract::place::{Content, Does, Place};
use backspin_contract::view::Value;
use backspin_contract::{Blob, decode, encode};
use egui::{Id, Rect};
use ui_theme::theme::look::Look;

pub use edge::{Added, Asked, For, Kept, Link, Picked, Wanted};
use open::{Key, Open, kept_name, subject};

use crate::{limits, looks};

/// How many frames a view stays open that nobody asks for: scrolling back and forth over an edge
/// must not close and open it.
const KEEP_FRAMES: u64 = 90;
/// The messages of the host one frame takes, and the bytes of views after which it takes no more.
const MOST_MESSAGES: usize = 256;
const MOST_BYTES: usize = 1 << 20;

/// The places of the app. It belongs to the frame's thread.
pub struct Places {
    link: Box<dyn Link>,
    kept: Box<dyn Kept>,
    frame: Cell<u64>,
    views: Cell<u64>,
    added: RefCell<Vec<Rc<Added>>>,
    addons: RefCell<Rc<Vec<AddonState>>>,
    /// Whether the host has said what there is.
    is_known: Cell<bool>,
    /// The switches the host has not confirmed yet.
    switched: RefCell<HashMap<String, bool>>,
    /// The add-ons that are on by the host's own word.
    confirmed: RefCell<HashSet<String>>,
    open: RefCell<HashMap<Key, Open>>,
    keys: RefCell<HashMap<ViewId, Key>>,
    asked: RefCell<Vec<Asked>>,
    /// The clips whose layers the host wants in a file, each with the number of its ask.
    to_draw: RefCell<Vec<(u64, ClipId, PathBuf)>>,
    /// The questions of this host that nobody has answered.
    waiting: RefCell<HashSet<u64>>,
    cancelled: RefCell<Vec<u64>>,
    /// The host that asked and worked is gone since the last look.
    is_host_gone: Cell<bool>,
    changed_clips: RefCell<Option<Vec<ClipId>>>,
    changed_pictures: RefCell<Vec<(String, String)>>,
    jobs: RefCell<Vec<JobState>>,
    failed: RefCell<Vec<(String, String)>>,
    /// How often each add-on failed at something.
    failures: RefCell<HashMap<String, u64>>,
    /// What the user hid, by `<add-on>/<contribution>`.
    hidden: RefCell<Vec<String>>,
    /// The keys the app gave pieces, by `add-on/piece` ([`Places::set_keys`]).
    shortcuts: RefCell<HashMap<String, Option<String>>>,
    /// The looks of the add-ons' own surfaces ([`crate::looks`]).
    looks: RefCell<Vec<looks::Own>>,
    picked: Cell<Option<Picked>>,
    around: Cell<Around>,
}

/// What goes on around the views, as only the app knows it ([`Places::stand_in`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Around {
    pub game_runs: bool,
    /// The add-ons are being started again: what is shown is from before.
    pub is_host_gone: bool,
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
            is_known: Cell::new(false),
            switched: RefCell::default(),
            confirmed: RefCell::default(),
            open: RefCell::default(),
            keys: RefCell::default(),
            asked: RefCell::default(),
            to_draw: RefCell::default(),
            waiting: RefCell::default(),
            cancelled: RefCell::default(),
            is_host_gone: Cell::new(false),
            changed_clips: RefCell::default(),
            changed_pictures: RefCell::default(),
            jobs: RefCell::default(),
            failed: RefCell::default(),
            failures: RefCell::default(),
            hidden: RefCell::default(),
            shortcuts: RefCell::default(),
            looks: RefCell::default(),
            picked: Cell::new(None),
            around: Cell::default(),
        }
    }

    /// Starts a frame: takes what the host sent and hides what nobody asked for any more. Says
    /// whether something changed that is on the screen.
    pub fn begin_frame(&self) -> bool {
        let frame = self.frame.get() + 1;
        self.frame.set(frame);
        let mut changed = false;
        let (mut messages, mut bytes) = (0, 0);
        while let Some(message) = self.link.receive() {
            messages += 1;
            if let FromHost::Shown { content, .. } = &message {
                bytes += content.0.len();
            }
            changed |= self.take(message);
            if messages == MOST_MESSAGES || bytes >= MOST_BYTES {
                changed = true;
                break;
            }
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
                // A new host knows none of our views: each is shown to it again. What the one
                // before it asked and worked on ended with it.
                self.forget_host();
                self.heard(addons);
                self.show_again();
            }
            FromHost::Addons(addons) => self.heard(addons),
            FromHost::Shown { view, revision, content } => {
                return self.shown(view, revision, &content.0);
            }
            FromHost::Resting(_)
            | FromHost::Log { .. }
            // The recorder's own; the app has another pipe.
            | FromHost::Step { .. }
            | FromHost::Order { .. }
            | FromHost::Release(_)
            | FromHost::Silent(_) => return false,
            FromHost::Ask { ask, addon, op } => {
                self.waiting.borrow_mut().insert(ask);
                self.asked.borrow_mut().push(Asked { ask, addon, what: Wanted::Op(op) });
            }
            FromHost::AskToSend { ask, addon, clips, bytes, to, knows_user } => {
                self.waiting.borrow_mut().insert(ask);
                let what = Wanted::ToSend { clips, bytes, to, knows_user };
                self.asked.borrow_mut().push(Asked { ask, addon, what });
            }
            FromHost::Draw { ask, clip, file } => {
                self.waiting.borrow_mut().insert(ask);
                self.to_draw.borrow_mut().push((ask, clip, file.into()));
            }
            FromHost::ClipsChanged(clips) => {
                let mut changed = self.changed_clips.borrow_mut();
                let is_any = clips.is_empty() || changed.as_ref().is_some_and(Vec::is_empty);
                let all = changed.get_or_insert_default();
                all.extend(clips);
                if is_any {
                    all.clear();
                }
            }
            FromHost::PictureKept { addon, name } => {
                self.changed_pictures.borrow_mut().push((addon, name));
            }
            FromHost::CancelAsk(ask) => {
                self.waiting.borrow_mut().remove(&ask);
                self.to_draw.borrow_mut().retain(|(asked, ..)| *asked != ask);
                self.cancelled.borrow_mut().push(ask);
            }
            FromHost::Jobs(jobs) => *self.jobs.borrow_mut() = jobs,
            FromHost::Failed { addon, text, .. } => {
                self.switched.borrow_mut().remove(&addon);
                *self.failures.borrow_mut().entry(addon.clone()).or_default() += 1;
                self.failed.borrow_mut().push((addon, text));
            }
        }
        true
    }

    /// The host's own list, with the switches it has not heard of yet.
    fn heard(&self, mut addons: Vec<AddonState>) {
        let on = addons.iter().filter(|addon| addon.is_on).map(|addon| addon.package.id.clone());
        *self.confirmed.borrow_mut() = on.collect();
        let mut switched = self.switched.borrow_mut();
        for addon in &mut addons {
            if let Some(is_on) = switched.get(&addon.package.id).copied() {
                if addon.is_on == is_on {
                    switched.remove(&addon.package.id);
                }
                addon.is_on = is_on;
            }
        }
        drop(switched);
        self.is_known.set(true);
        self.set_addons(addons);
    }

    /// Changes the add-on `id` as the list has it, before the host says so.
    fn change(&self, id: &str, change: impl FnOnce(&mut AddonState)) {
        let mut addons = self.addons().as_ref().clone();
        if let Some(addon) = addons.iter_mut().find(|addon| addon.package.id == id) {
            change(addon);
            self.set_addons(addons);
        }
    }

    /// Switches an add-on on or off.
    pub fn switch(&self, id: &str, is_on: bool) {
        self.switched.borrow_mut().insert(id.to_owned(), is_on);
        self.change(id, |addon| addon.is_on = is_on);
        self.link.send(ToHost::Switch { addon: id.to_owned(), is_on });
    }

    /// Whether the add-on `id` is on by the host's last word, so also for every other program: a
    /// switch the user just pressed counts in the app at once and here only when the host kept it.
    pub fn is_confirmed_on(&self, id: &str) -> bool {
        self.confirmed.borrow().contains(id)
    }

    /// Whether the host has not confirmed a switch yet.
    pub fn is_switching(&self) -> bool {
        !self.switched.borrow().is_empty()
    }

    /// Takes a permission back from an add-on, or gives it again.
    pub fn allow(&self, id: &str, permission: &Permission, is_allowed: bool) {
        self.change(id, |addon| {
            addon.refused.retain(|refused| refused != permission);
            if !is_allowed {
                addon.refused.push(permission.clone());
            }
        });
        let (addon, permission) = (id.to_owned(), permission.clone());
        self.link.send(ToHost::Allow { addon, permission, is_allowed });
    }

    /// Changes these of an add-on's settings `whom` it is for; `None` takes a value back.
    pub fn save_settings(
        &self,
        id: &str,
        whom: For<'_>,
        values: &BTreeMap<String, Option<SettingValue>>,
    ) {
        let into = |own: &mut Blob| {
            let mut all: SettingValues = decode(&own.0).unwrap_or_default();
            for (key, value) in values {
                match value {
                    Some(value) => drop(all.insert(key.clone(), value.clone())),
                    None => drop(all.remove(key)),
                }
            }
            *own = Blob(encode(&all));
        };
        let game = match whom {
            For::All => None,
            For::Game(game) => Some(game.to_owned()),
        };
        self.change(id, |addon| match &game {
            Some(game) => into(addon.games.entry(game.clone()).or_default()),
            None => into(&mut addon.settings),
        });
        let (addon, values) = (id.to_owned(), Blob(encode(values)));
        self.link.send(ToHost::SaveSettings { addon, game, values });
    }

    /// Whether the host has said which add-ons there are.
    pub fn is_known(&self) -> bool {
        self.is_known.get()
    }

    /// What the add-ons that are on bring, in its order and each with the key it has.
    fn gathered(&self, addons: &[AddonState]) -> Vec<Rc<Added>> {
        let keys = self.shortcuts.borrow();
        let mut added: Vec<Rc<Added>> = Vec::new();
        for addon in addons.iter().filter(|addon| addon.is_on) {
            let all = addon.package.setup.contributions.iter();
            added.extend(all.map(|contribution| {
                let mut contribution = contribution.clone();
                // Also one that wishes none: it may do what a piece with a key does.
                let name = format!("{}/{}", addon.package.id, contribution.id);
                if let Some(key) = keys.get(&name) {
                    contribution.key.clone_from(key);
                }
                Rc::new(Added {
                    addon: addon.package.id.clone(),
                    addon_name: addon.package.name.clone(),
                    contribution,
                })
            }));
        }
        added.sort_by_key(|added| added.contribution.order);
        added
    }

    fn set_addons(&self, addons: Vec<AddonState>) {
        let added = self.gathered(&addons);
        // A view of an add-on that is off is gone at once.
        let is_off =
            |key: &&Key| !addons.iter().any(|addon| addon.is_on && addon.package.id == key.0);
        let gone: Vec<Key> = self.open.borrow().keys().filter(is_off).cloned().collect();
        for key in gone {
            self.close(&key);
        }
        *self.added.borrow_mut() = added;
        let looks = looks::own(&addons, &self.looks.borrow());
        *self.looks.borrow_mut() = looks;
        *self.addons.borrow_mut() = Rc::new(addons);
    }

    fn show_again(&self) {
        for (key, open) in self.open.borrow_mut().iter_mut() {
            open.revision = 0;
            open.is_asked_again = false;
            self.ask_for(key, open);
        }
    }

    fn ask_for(&self, (addon, contribution, _): &Key, open: &Open) {
        let (addon, contribution) = (addon.clone(), contribution.clone());
        let (view, about) = (open.view, open.about.clone());
        self.link.send(ToHost::Show { view, addon, contribution, about });
    }

    /// Asks for the whole content of a view, once until it comes (module doc, Revisions).
    fn ask_again(&self, key: &Key, open: &mut Open) {
        open.revision = 0;
        if !std::mem::replace(&mut open.is_asked_again, true) {
            self.link.send(ToHost::Hide(open.view));
            self.ask_for(key, open);
        }
    }

    fn shown(&self, view: ViewId, revision: u64, bytes: &[u8]) -> bool {
        let keys = self.keys.borrow();
        let Some(key) = keys.get(&view) else { return false };
        let mut open = self.open.borrow_mut();
        let Some(open) = open.get_mut(key) else { return false };
        open.answers += 1;
        let has_acted = std::mem::take(&mut open.has_acted);
        // As before, with newer actions. After something the user did that is an answer too: what
        // they changed was not taken over.
        if bytes.is_empty() {
            if open.revision > 0 && open.revision + 1 == revision {
                open.revision = revision;
            } else {
                self.ask_again(key, open);
            }
            return has_acted;
        }
        let content = match decode::<Content>(bytes) {
            Ok(content) => content,
            Err(error) => {
                tracing::warn!(addon = key.0, contribution = key.1, %error, "a view does not read");
                self.ask_again(key, open);
                return false;
            }
        };
        open.revision = revision;
        open.is_asked_again = false;
        open.is_old = false;
        let is_refused = limits::content(&content).err();
        if let Some(name) = kept_name(key) {
            self.kept.keep(&name, if is_refused.is_some() { &[] } else { bytes });
        }
        let content = match (is_refused, content) {
            (None, content) => content,
            (Some(why), Content::View(_)) => {
                tracing::warn!(addon = key.0, contribution = key.1, ?why, "a view is not shown");
                limits::refused(why, &self.name_of(&key.0))
            }
            (Some(why), _) => {
                tracing::warn!(addon = key.0, contribution = key.1, ?why, "it is not shown");
                Content::Nothing
            }
        };
        open.content = Some(Rc::new(content));
        true
    }

    /// The name the user knows an add-on by.
    fn name_of(&self, id: &str) -> String {
        let addons = self.addons();
        let own = addons.iter().find(|addon| addon.package.id == id);
        own.map_or(id, |addon| &addon.package.name).to_owned()
    }

    /// What a view showed when the app ran last. One that does not read or is too large is thrown
    /// away: it would do the same at every start.
    fn kept(&self, key: &Key) -> Option<Rc<Content>> {
        let name = kept_name(key)?;
        let content = decode::<Content>(&self.kept.load(&name)?).ok();
        let content = content.filter(|content| limits::content(content).is_ok());
        if content.is_none() {
            self.kept.keep(&name, &[]);
        }
        content.map(Rc::new)
    }

    /// Who adds something to a place, in order; with a game, those for that game or for all.
    pub fn at(&self, place: &Place, game: Option<&str>) -> Vec<Rc<Added>> {
        let mut added = self.at_every_game(place);
        added.retain(|added| {
            let own = added.contribution.game.as_deref();
            own.is_none_or(|own| Some(own) == game)
        });
        added
    }

    /// Everything at a place whatever its game, for a page that sorts it by game itself.
    pub fn at_every_game(&self, place: &Place) -> Vec<Rc<Added>> {
        let hidden = self.hidden.borrow();
        let fits = |added: &&Rc<Added>| {
            let own = &added.contribution;
            own.place == *place && !hidden.contains(&format!("{}/{}", added.addon, own.id))
        };
        self.added.borrow().iter().filter(fits).cloned().collect()
    }

    /// What a contribution shows for a subject: its last content, or nothing yet.
    pub fn show(&self, added: &Added, about: About) -> Option<Rc<Content>> {
        let key = (added.addon.clone(), added.contribution.id.clone(), about);
        self.open_again(added, &key);
        self.show_key(key)
    }

    /// Asks once more for a menu's entries when the menu opens again while its view still stands:
    /// the add-on hears of every opening.
    fn open_again(&self, added: &Added, key: &Key) {
        let open = self.open.borrow();
        let Some(open) = open.get(key).filter(|_| added.contribution.place == Place::ClipMenu)
        else {
            return;
        };
        if open.asked_in + 1 < self.frame.get() {
            self.ask_for(key, open);
        }
    }

    /// Whether a contribution is there now: one that decides it itself is asked, and is not there
    /// until it has said so.
    pub fn stands(&self, added: &Added) -> bool {
        added.contribution.does != Does::Asks
            || self.show(added, About::Whether).is_some_and(|said| *said != Content::Nothing)
    }

    /// What an open sheet shows.
    pub fn show_sheet(&self, addon: &str, id: &str) -> Option<Rc<Content>> {
        self.show_key((addon.to_owned(), id.to_owned(), About::None))
    }

    fn show_key(&self, (addon, contribution, about): Key) -> Option<Rc<Content>> {
        let key = (addon, contribution, subject(&about));
        let mut all = self.open.borrow_mut();
        if let Some(open) = all.get_mut(&key) {
            let before = std::mem::replace(&mut open.asked_in, self.frame.get());
            if open.about != about {
                open.about = about;
                open.is_old |= before + 1 < open.asked_in;
                self.ask_for(&key, open);
            }
            return open.content.clone().filter(|_| !open.is_old);
        }
        self.views.set(self.views.get() + 1);
        let view = ViewId(self.views.get());
        let content = self.kept(&key);
        self.keys.borrow_mut().insert(view, key.clone());
        let open = Open {
            view,
            about,
            is_old: false,
            asked_in: self.frame.get(),
            revision: 0,
            content: content.clone(),
            is_asked_again: false,
            answers: 0,
            has_acted: false,
        };
        self.ask_for(&key, &open);
        all.insert(key, open);
        content
    }

    /// The user did something in a view that [`Places::show`] gave.
    pub fn act(&self, added: &Added, about: &About, action: u32, value: Value) {
        let key = (added.addon.clone(), added.contribution.id.clone(), about.clone());
        self.act_key(&key, action, value);
    }

    /// [`Self::act`] for what the user decides nothing by: where their pointer is, the middle of a
    /// drag. What was picked before still counts.
    pub fn goes_on(&self, added: &Added, about: &About, action: u32, value: Value) {
        let key = (added.addon.clone(), added.contribution.id.clone(), about.clone());
        let picked = self.picked.get();
        self.act_key(&key, action, value);
        self.picked.set(picked);
    }

    pub fn act_in_sheet(&self, addon: &str, id: &str, action: u32, value: Value) {
        self.act_key(&(addon.to_owned(), id.to_owned(), About::None), action, value);
    }

    /// Whether the add-on hears what the user does in a view now: it has answered in this run.
    pub fn hears(&self, added: &Added, about: &About) -> bool {
        let key = (added.addon.clone(), added.contribution.id.clone(), about.clone());
        self.open.borrow().get(&key).is_some_and(|open| open.revision > 0)
    }

    /// Has the host keep the secrets the user typed for `addon`, by their names.
    pub fn keep_secrets(&self, addon: &str, values: Vec<(String, String)>) {
        self.link.send(ToHost::SetSecrets { addon: addon.to_owned(), values });
    }

    /// Says what goes on around the views, for looks that depend on it. Whether it is new.
    pub fn stand_in(&self, around: Around) -> bool {
        self.around.replace(around) != around
    }

    pub(crate) fn around(&self) -> Around {
        self.around.get()
    }

    /// Says where on the screen the last [`Self::run`] or [`Self::act`] was picked, and what gets
    /// the focus back when what it opens there closes.
    pub fn picked_at(&self, rect: Rect, from: Option<Id>) {
        self.picked.set(Some(Picked { rect, from }));
    }

    /// Where the last pick was, if whoever picked said so.
    pub fn picked(&self) -> Option<Picked> {
        self.picked.get()
    }

    fn act_key(&self, key: &Key, action: u32, value: Value) {
        self.picked.set(None);
        let mut open = self.open.borrow_mut();
        let Some(open) = open.get_mut(key) else { return };
        // What was kept from an earlier run has no actions until the add-on has answered.
        if open.revision > 0 {
            open.has_acted = true;
            self.link.send(ToHost::Act { view: open.view, revision: open.revision, action, value });
        }
    }

    /// A number that rises with every answer of the add-on in a view, and with every failure it
    /// reports: until then a control shows what the user made of it.
    pub fn answers(&self, added: &Added, about: &About) -> u64 {
        let key = (added.addon.clone(), added.contribution.id.clone(), about.clone());
        let answers = self.open.borrow().get(&key).map_or(0, |open| open.answers);
        answers + self.failures.borrow().get(&added.addon).copied().unwrap_or(0)
    }

    /// Picks a contribution that runs: a menu entry, a command, a tool.
    pub fn run(&self, added: &Added, about: About) {
        self.picked.set(None);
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

    /// The clips whose layers the host asked for since the last call ([`FromHost::Draw`]), to be
    /// answered with [`Self::answer`].
    pub fn take_to_draw(&self) -> Vec<(u64, ClipId, PathBuf)> {
        self.to_draw.take()
    }

    /// The asks add-ons no longer wait for.
    pub fn take_cancelled(&self) -> Vec<u64> {
        self.cancelled.take()
    }

    /// The host is gone: its questions and its jobs are nobody's any more.
    pub fn forget_host(&self) {
        self.asked.borrow_mut().clear();
        self.to_draw.borrow_mut().clear();
        self.waiting.borrow_mut().clear();
        self.cancelled.borrow_mut().clear();
        self.jobs.borrow_mut().clear();
        self.is_host_gone.set(true);
    }

    /// Whether the host went since the last call: what the app still shows of it goes, before
    /// [`Self::take_asked`] says what a new one asks.
    pub fn take_host_gone(&self) -> bool {
        self.is_host_gone.take()
    }

    /// The clips the host changed since the last call; an empty list means any may have.
    pub fn take_changed_clips(&self) -> Option<Vec<ClipId>> {
        self.changed_clips.take()
    }

    /// Answers a question once; one whose add-on waits no longer, or whose host is gone, is not
    /// answered.
    /// The pictures add-ons kept anew since the last call: the add-on and the name.
    pub fn take_changed_pictures(&self) -> Vec<(String, String)> {
        self.changed_pictures.take()
    }

    pub fn answer(&self, ask: u64, result: Result<Vec<u8>, Fault>) {
        if !self.waiting.borrow_mut().remove(&ask) {
            return;
        }
        self.link.send(ToHost::Answer { ask, result: result.map(Blob) });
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

    /// The look of the add-on's own surfaces, while it has one and the user has not switched it
    /// off ([`crate::looks::dressed`]).
    pub fn look_of(&self, addon: &str) -> Option<Arc<Look>> {
        let looks = self.looks.borrow();
        let own = looks.iter().find(|own| own.addon == addon)?;
        let is_off = |piece: &String| {
            piece.strip_prefix(addon).and_then(|rest| rest.strip_prefix('/')) == Some(looks::OWN)
        };
        (!self.hidden.borrow().iter().any(is_off)).then(|| Arc::clone(&own.look))
    }

    /// What the user hid, by `<add-on>/<contribution>`.
    pub fn set_hidden(&self, hidden: Vec<String>) {
        *self.hidden.borrow_mut() = hidden;
    }

    /// The keys pieces have instead of the ones their add-ons ask for, by `add-on/piece`; one
    /// without a key has none for now.
    pub fn set_keys(&self, keys: HashMap<String, Option<String>>) {
        if *self.shortcuts.borrow() == keys {
            return;
        }
        *self.shortcuts.borrow_mut() = keys;
        let added = self.gathered(&self.addons());
        *self.added.borrow_mut() = added;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use backspin_contract::clip::Span;
    use backspin_contract::op::Op;
    use backspin_contract::package::{Package, Setup};
    use backspin_contract::place::Contribution;
    use backspin_contract::view::{Kind, Node};

    use super::*;

    /// A host the test plays by hand.
    #[derive(Clone, Default)]
    struct ByHand {
        said: Rc<RefCell<Vec<ToHost>>>,
        next: Rc<RefCell<VecDeque<FromHost>>>,
    }

    impl Link for ByHand {
        fn send(&self, message: ToHost) {
            self.said.borrow_mut().push(message);
        }

        fn receive(&self) -> Option<FromHost> {
            self.next.borrow_mut().pop_front()
        }
    }

    impl ByHand {
        fn shows(&self, view: ViewId, revision: u64, content: Vec<u8>) {
            let content = Blob(content);
            self.next.borrow_mut().push_back(FromHost::Shown { view, revision, content });
        }

        fn was_asked_to_show(&self) -> usize {
            let is_show = |said: &&ToHost| matches!(said, ToHost::Show { .. });
            self.said.borrow().iter().filter(is_show).count()
        }
    }

    struct NothingKept;

    impl Kept for NothingKept {
        fn load(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
        fn keep(&self, _: &str, _: &[u8]) {}
    }

    fn words(text: &str) -> Vec<u8> {
        encode(&Content::View(Node::from(Kind::Section { title: text.to_owned() })))
    }

    fn title(content: &Content) -> &str {
        match content {
            Content::View(Node { kind: Kind::Section { title }, .. }) => title,
            _ => "",
        }
    }

    /// The places with one add-on's page open, and its view.
    fn page() -> (ByHand, Places, Rc<Added>, ViewId) {
        open_at(&Place::Page)
    }

    /// The same at another place.
    fn open_at(place: &Place) -> (ByHand, Places, Rc<Added>, ViewId) {
        let host = ByHand::default();
        let places = Places::new(Box::new(host.clone()), Box::new(NothingKept));
        let own = Contribution::new("page", place.clone(), "Matches");
        let setup = Setup { contributions: vec![own], ..Setup::default() };
        let package = Package { id: "matches".to_owned(), setup, ..Package::default() };
        let addons = vec![AddonState { package, is_on: true, ..AddonState::default() }];
        host.next.borrow_mut().push_back(FromHost::Addons(addons));
        places.begin_frame();
        let added = places.at(place, None).remove(0);
        assert_eq!(places.show(&added, About::None), None);
        let asked = host.said.borrow().last().cloned();
        let Some(ToHost::Show { view, .. }) = asked else { panic!("the view is asked for") };
        (host, places, added, view)
    }

    fn confirm() -> Op {
        let text = |own: &str| own.to_owned();
        Op::Confirm { title: text("Delete?"), text: text(""), yes: text("Delete"), is_danger: true }
    }

    /// Regression: only the first opening of a clip's menu told the add-on, so what it reads anew
    /// when a menu opens stayed as old as the first one while the app stood open.
    #[test]
    fn an_add_on_hears_of_every_opening_of_a_menu_and_of_a_page_once() {
        for (place, wanted) in [(&Place::ClipMenu, 2), (&Place::Page, 1)] {
            let (host, places, added, view) = open_at(place);
            host.shows(view, 1, words("one"));
            for _ in 0..3 {
                places.begin_frame();
                assert!(places.show(&added, About::None).is_some());
            }
            assert_eq!(host.was_asked_to_show(), 1, "it stays open");
            places.begin_frame();
            places.begin_frame();
            let stands = places.show(&added, About::None);
            assert_eq!(stands.as_deref().map(title), Some("one"), "and says what it said");
            assert_eq!(host.was_asked_to_show(), wanted);
        }
    }

    #[test]
    fn what_a_host_asked_ends_with_it_and_the_next_one_may_ask_under_the_same_number() {
        let (host, places, ..) = page();
        let ask = || FromHost::Ask { ask: 1, addon: "matches".to_owned(), op: confirm() };
        let says = |message| host.next.borrow_mut().push_back(message);
        let draw = || FromHost::Draw { ask: 2, clip: ClipId::default(), file: "reel".to_owned() };
        says(ask());
        says(FromHost::Jobs(vec![JobState::default()]));
        says(draw());
        places.begin_frame();
        assert_eq!((places.take_asked().len(), places.jobs().len()), (1, 1));

        says(FromHost::Welcome { contract: 1, addons: places.addons().to_vec() });
        places.begin_frame();
        assert!(places.take_host_gone(), "the app puts the old question away");
        assert!(places.take_asked().is_empty() && places.jobs().is_empty());
        assert_eq!(places.take_to_draw(), []);
        assert!(!places.take_host_gone(), "once");
        places.answer(1, Ok(Vec::new()));
        places.answer(2, Ok(Vec::new()));
        let answers = || {
            let is_answer = |said: &&ToHost| matches!(said, ToHost::Answer { .. });
            host.said.borrow().iter().filter(is_answer).count()
        };
        assert_eq!(answers(), 0, "the new host never hears an answer to the old one");

        says(ask());
        places.begin_frame();
        assert_eq!(places.take_asked().len(), 1);
        places.answer(1, Ok(Vec::new()));
        places.answer(1, Ok(Vec::new()));
        assert_eq!(answers(), 1, "once");
        says(draw());
        places.begin_frame();
        assert_eq!(places.take_to_draw(), [(2, ClipId::default(), PathBuf::from("reel"))]);
        assert_eq!(places.take_to_draw(), [], "once");
        places.answer(2, Ok(Vec::new()));
        assert_eq!(answers(), 2);
        says(draw());
        says(FromHost::CancelAsk(2));
        places.begin_frame();
        assert_eq!(places.take_to_draw(), [], "called off before it began");
    }

    #[test]
    fn a_frame_takes_a_part_of_a_flood_and_says_there_is_more() {
        let (host, places, ..) = page();
        for _ in 0..=MOST_MESSAGES {
            host.next.borrow_mut().push_back(FromHost::Resting(ViewId(99)));
        }
        assert!(places.begin_frame());
        assert_eq!(host.next.borrow().len(), 1);
        assert!(!places.begin_frame());

        let (host, places, _, view) = page();
        for revision in 1..=4 {
            host.shows(view, revision, words(&"a".repeat(MOST_BYTES / 2)));
        }
        assert!(places.begin_frame());
        assert_eq!(host.next.borrow().len(), 2, "large views count by their size");
    }

    /// Keeps in memory.
    #[derive(Clone, Default)]
    struct InMemory(Rc<RefCell<HashMap<String, Vec<u8>>>>);

    impl Kept for InMemory {
        fn load(&self, key: &str) -> Option<Vec<u8>> {
            self.0.borrow().get(key).cloned()
        }

        fn keep(&self, key: &str, content: &[u8]) {
            self.0.borrow_mut().insert(key.to_owned(), content.to_vec());
        }
    }

    #[test]
    fn a_kept_view_that_is_too_large_or_does_not_read_is_thrown_away() {
        let large = Node { children: vec![Node::default(); limits::NODES], ..Node::default() };
        for bytes in [encode(&Content::View(large)), b"no content at all".to_vec()] {
            let kept = InMemory::default();
            kept.keep("matches/page/", &bytes);
            let places = Places::new(Box::new(ByHand::default()), Box::new(kept.clone()));
            let contribution = Contribution::new("page", Place::Page, "Matches");
            let (addon, addon_name) = ("matches".to_owned(), "Matches".to_owned());
            let added = Added { addon, addon_name, contribution };
            assert_eq!(places.show(&added, About::None), None);
            assert_eq!(kept.load("matches/page/").as_deref(), Some([].as_slice()));
        }
    }

    #[test]
    fn an_unchanged_view_answers_to_its_newest_revision() {
        let (host, places, added, view) = page();
        host.shows(view, 1, words("Today"));
        host.shows(view, 2, Vec::new());
        places.begin_frame();
        assert_eq!(title(&places.show(&added, About::None).unwrap()), "Today");
        places.act(&added, &About::None, 7, Value::None);
        let act = ToHost::Act { view, revision: 2, action: 7, value: Value::None };
        assert_eq!(host.said.borrow().last(), Some(&act));
    }

    #[test]
    fn a_page_that_decides_whether_it_is_there_stands_once_it_said_so() {
        let (host, places, added, _) = page();
        assert!(places.stands(&added), "one that never said it would decide");
        let mut contribution = added.contribution.clone();
        contribution.does = Does::Asks;
        let added = Added { contribution, ..added.as_ref().clone() };
        assert!(!places.stands(&added));
        let asked = host.said.borrow().last().cloned();
        let Some(ToHost::Show { view, about, .. }) = asked else { panic!("it is asked") };
        assert_eq!(about, About::Whether);
        host.shows(view, 1, encode(&Content::View(Node::default())));
        places.begin_frame();
        assert!(places.stands(&added));
        host.shows(view, 2, encode(&Content::Nothing));
        places.begin_frame();
        assert!(!places.stands(&added), "its last match was deleted");
    }

    #[test]
    fn a_gap_in_the_revisions_asks_for_the_whole_and_answers_nothing_until_it_is_there() {
        let (host, places, added, view) = page();
        host.shows(view, 1, words("Today"));
        host.shows(view, 3, Vec::new());
        host.shows(view, 4, Vec::new());
        places.begin_frame();
        assert_eq!(title(&places.show(&added, About::None).unwrap()), "Today", "it stands");
        assert_eq!(host.was_asked_to_show(), 2, "asked again once");
        places.act(&added, &About::None, 7, Value::None);
        assert!(!host.said.borrow().iter().any(|said| matches!(said, ToHost::Act { .. })));
        host.shows(view, 5, b"no content at all".to_vec());
        host.shows(view, 6, words("Yesterday"));
        places.begin_frame();
        assert_eq!(title(&places.show(&added, About::None).unwrap()), "Yesterday");
        places.act(&added, &About::None, 7, Value::None);
        let act = ToHost::Act { view, revision: 6, action: 7, value: Value::None };
        assert_eq!(host.said.borrow().last(), Some(&act));
    }

    #[test]
    fn a_fast_scrub_leaves_one_open_view_that_ends_on_the_newest_frame() {
        let (host, places, added, _) = page();
        host.said.borrow_mut().clear();
        let frame = |at: i64| About::Frames {
            clip: ClipId(1),
            from: Span(at),
            step_us: 16_666,
            count: 1,
            surface: 1,
            drawn: Blob::default(),
        };
        for at in 0..200 {
            places.begin_frame();
            assert_eq!(places.show(&added, frame(at)), None);
        }
        let said = host.said.take();
        let views: Vec<ViewId> = said
            .iter()
            .filter_map(|said| match said {
                ToHost::Show { view, .. } => Some(*view),
                _ => None,
            })
            .collect();
        assert_eq!(views.len(), 200, "each is asked for");
        assert!(views.iter().all(|view| *view == views[0]), "in one view");
        assert!(matches!(said.last(), Some(ToHost::Show { about, .. }) if *about == frame(199)));

        // The answer that is there stands until the next one comes.
        host.shows(views[0], 1, words("Frame 199"));
        places.begin_frame();
        assert_eq!(title(&places.show(&added, frame(200)).unwrap()), "Frame 199");
        // After a while of playing it is another moment's.
        places.begin_frame();
        places.begin_frame();
        assert_eq!(places.show(&added, frame(900)), None);
        host.shows(views[0], 2, words("Frame 900"));
        places.begin_frame();
        assert_eq!(title(&places.show(&added, frame(900)).unwrap()), "Frame 900");
    }

    #[test]
    fn a_list_from_before_a_switch_does_not_turn_it_back_and_a_failure_does() {
        let (host, places, ..) = page();
        let says = |is_on| {
            let mut addons = places.addons().to_vec();
            for addon in &mut addons {
                addon.is_on = is_on;
            }
            host.next.borrow_mut().push_back(FromHost::Addons(addons));
            places.begin_frame();
            places.addons()[0].is_on
        };
        places.switch("matches", false);
        assert!(places.at(&Place::Page, None).is_empty(), "its page is gone at once");
        assert!(!says(true), "the host had not heard of it");
        assert!(!says(false));
        assert!(says(true), "from here on the host's word holds");

        places.switch("matches", false);
        let (addon, text) = ("matches".to_owned(), "It would not stop".to_owned());
        let failed =
            FromHost::Failed { addon, what: "switch".to_owned(), text, detail: String::new() };
        host.next.borrow_mut().push_back(failed);
        assert!(says(true));
    }

    #[test]
    fn what_changed_in_the_library_is_one_list_and_everything_stays_everything() {
        let (host, places, ..) = page();
        let changed = |clips: &[u128]| {
            let clips = clips.iter().map(|id| ClipId(*id)).collect();
            host.next.borrow_mut().push_back(FromHost::ClipsChanged(clips));
        };
        assert_eq!(places.take_changed_clips(), None);
        changed(&[1]);
        changed(&[2]);
        places.begin_frame();
        assert_eq!(places.take_changed_clips(), Some(vec![ClipId(1), ClipId(2)]));
        changed(&[]);
        changed(&[3]);
        places.begin_frame();
        assert_eq!(places.take_changed_clips(), Some(Vec::new()));
    }
}

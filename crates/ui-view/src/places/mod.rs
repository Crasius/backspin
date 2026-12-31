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
//!   view nobody asked for in `KEEP_FRAMES` frames is hidden again, and those of a page the user
//!   left at once ([`Places::left`]). A stretch of a layer's frames goes after `KEEP_STRETCHES`: the clip is
//!   past it, and a page that stands still while a clip plays counts few frames. No page opens or closes
//!   anything. A clip's menu that opens again before that is asked for again: the add-on hears of
//!   every opening, and what it said last stands meanwhile.
//! - **Nothing waits.** The content is the last one the add-on sent; until the first one comes
//!   it is what was kept from an earlier run ([`Kept`]), or nothing. When one arrives the app is
//!   asked to repaint.
//! - **Revisions.** An empty `Shown` says "as the revision before". It counts only on exactly that
//!   one; after a gap, or after content that does not read, the whole of it is asked for again, and
//!   until it comes the last content stands without answering. The view stays open meanwhile.
//! - **One frame of a layer is one view**, whichever frame it is: while the pointer scrubs, the same
//!   view is asked for the newest one, the host passes over the frames nobody waits for any more,
//!   and what came last stands until the next is there; so it is while the user changes how the
//!   layer looks. A view not asked for in the frame before starts empty: what it holds is another
//!   moment's.
//! - **What the user switches is shown at once** ([`Places::switch`], [`Places::allow`],
//!   [`Places::save_settings`]) and stands until the host's own list says otherwise. A list the
//!   host sent before it heard of a switch does not turn it back (`Places::set_addons`).
//! - **A new host is a new beginning.** What the one before asked, and the jobs it ran, end with it
//!   ([`Places::take_host_gone`]); an answer to one of its questions goes nowhere.
//! - **A frame takes a bounded part** of what the host sent (`MOST_MESSAGES`, `MOST_BYTES`);
//!   the rest is there in the next one.
//! - A view that is too large is not shown (`crate::limits`), and one that was kept is thrown
//!   away.
//! - **Regions and areas** ([`Pick`]): who stands beside, around and instead of what is there.
//! - **A pick in a menu goes to what stood there** when the menu opened ([`Places::choose`]).
//! - **Where something was picked is kept** until the next pick ([`Places::picked_at`]): a small
//!   dialog the add-on opens for it comes some frames later and stands there.
//! - The pipe is behind [`Link`], so a test plays the host.

mod areas;
mod choices;
mod edge;
mod open;
mod shows;
mod wants;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::link::{AddonState, FromHost, JobState, ShownWall, ToHost};
use backspin_contract::message::ViewId;
use backspin_contract::moving::{MovePage, MoveState};
use backspin_contract::op::Fault;
use backspin_contract::package::{Permission, SettingValue, SettingValues};
use backspin_contract::place::Place;
use backspin_contract::{Blob, decode, encode};
use bsp_view::Probe;
use egui::{Id, Rect};
use ui_theme::theme::look::Look;

pub(crate) use areas::{Here, STANDS, Seen, Standing};
pub use areas::{Pick, Taken};
pub use choices::Answer;
pub use edge::{Added, Asked, For, Kept, Link, Picked, Wanted};
use open::{Key, Open};
pub use wants::Wants;

use crate::areas::Composition;
use crate::looks;

/// How many frames a view stays open that nobody asks for: scrolling back and forth over an edge
/// must not close and open it.
const KEEP_FRAMES: u64 = 90;
/// The same for a stretch of a layer's frames.
const KEEP_STRETCHES: u64 = 4;
/// The messages of the host one frame takes, and the bytes of views after which it takes no more.
const MOST_MESSAGES: usize = 256;
const MOST_BYTES: usize = 1 << 20;

/// One run of an add-on, from its first answer until it stops or its host is gone ([`Places::run_of`]). No two
/// are the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run(u64);

/// How the move of clips stands, as the host said it; none while there is no move.
pub struct MoveSaid(pub Option<Box<MoveState>>);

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
    /// The run of each add-on that runs and was asked for, and the number of the last.
    runs: RefCell<HashMap<String, Run>>,
    last_run: Cell<u64>,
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
    /// The wall as the host was told of it last ([`Places::wall_shows`]).
    wall: RefCell<Option<Box<ShownWall>>>,
    changed_pictures: RefCell<Vec<(String, String)>>,
    jobs: RefCell<Vec<JobState>>,
    /// What the host said of the move of clips since the last look ([`Places::take_move`]).
    moves: RefCell<Option<MoveSaid>>,
    /// The clips of it that were asked for ([`Places::take_move_pages`]).
    move_pages: RefCell<Vec<MovePage>>,
    failed: RefCell<Vec<(String, String)>>,
    wants: RefCell<Vec<Wants>>,
    /// How often each add-on failed at something.
    failures: RefCell<HashMap<String, u64>>,
    /// What the user hid, by `<add-on>/<piece>`, as the host said last.
    hidden: RefCell<Vec<String>>,
    /// Who stands in each region somebody stands in ([`Places::here`]).
    regions: RefCell<HashMap<String, Rc<Here>>>,
    /// The same by every name such a region is or lies in ([`Places::taken`]).
    within: RefCell<HashMap<String, areas::Within>>,
    picks: RefCell<Rc<Vec<Pick>>>,
    /// Whose tab the user picked in each area and region ([`Places::tabs`]).
    tabs: RefCell<Rc<BTreeMap<String, String>>>,
    /// The picks each switch took that the host has not confirmed.
    taken_by: RefCell<HashMap<String, Vec<Pick>>>,
    /// What the areas are composed of in this frame, each by its place and its width.
    composed: RefCell<HashMap<(bsp_view::Id, u32), Rc<Composition>>>,
    /// What each contribution showed at its place in the last frame, and in this one so far.
    last: RefCell<HashMap<bsp_view::Id, areas::Last>>,
    /// Whether the older parts of an area stand elsewhere, with the frame that found it out.
    moved: RefCell<HashMap<String, (u64, bool)>>,
    /// The keys the app gave pieces, by `add-on/piece` ([`Places::set_keys`]).
    shortcuts: RefCell<HashMap<String, Option<String>>>,
    /// The looks of the add-ons' own surfaces ([`crate::looks`]).
    looks: RefCell<Vec<looks::Own>>,
    picked: Cell<Option<Picked>>,
    around: Cell<Around>,
    /// The tool that watches every view drawn here ([`Self::watch`]).
    probe: RefCell<Option<Rc<Probe>>>,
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
            runs: RefCell::default(),
            last_run: Cell::new(0),
            keys: RefCell::default(),
            asked: RefCell::default(),
            to_draw: RefCell::default(),
            waiting: RefCell::default(),
            cancelled: RefCell::default(),
            is_host_gone: Cell::new(false),
            changed_clips: RefCell::default(),
            wall: RefCell::default(),
            changed_pictures: RefCell::default(),
            jobs: RefCell::default(),
            moves: RefCell::default(),
            move_pages: RefCell::default(),
            failed: RefCell::default(),
            wants: RefCell::default(),
            failures: RefCell::default(),
            hidden: RefCell::default(),
            regions: RefCell::default(),
            within: RefCell::default(),
            picks: RefCell::default(),
            tabs: RefCell::default(),
            taken_by: RefCell::default(),
            composed: RefCell::default(),
            last: RefCell::default(),
            moved: RefCell::default(),
            shortcuts: RefCell::default(),
            looks: RefCell::default(),
            picked: Cell::new(None),
            around: Cell::default(),
            probe: RefCell::default(),
        }
    }

    /// Starts a frame: takes what the host sent and hides what nobody asked for any more. Says
    /// whether something changed that is on the screen, which takes another frame to settle. A stretch of a
    /// layer's frames does not: it is drawn ahead, and stands at its place without any layout.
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
        self.close_all(|_, open| {
            open.asked_in + if open.is_stretch() { KEEP_STRETCHES } else { KEEP_FRAMES } < frame
        });
        self.begin_areas();
        changed
    }

    fn take(&self, message: FromHost) -> bool {
        match message {
            FromHost::Welcome { addons, .. } => {
                // A new host knows none of our views: each is shown to it again. What the one
                // before it asked and worked on ended with it.
                self.forget_host();
                if let Some(wall) = &*self.wall.borrow() {
                    self.link.send(ToHost::Wall(wall.clone()));
                }
                self.heard(addons);
                self.show_again();
            }
            FromHost::Addons(addons) => self.heard(addons),
            FromHost::Stand(changed) => self.stand(changed),
            FromHost::Shown { view, revision, content } => {
                return self.shown(view, revision, &content.0);
            }
            FromHost::Done(view) => return self.is_done(view),
            FromHost::Resting(_)
            | FromHost::Log { .. }
            // The recorder's own; the app has another pipe.
            | FromHost::Step { .. }
            | FromHost::Order { .. }
            | FromHost::Release(_)
            | FromHost::Silent(_)
            | FromHost::Took(_)
            | FromHost::Say { .. } => return false,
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
            FromHost::Moves(state) => *self.moves.borrow_mut() = Some(MoveSaid(state)),
            FromHost::MovePage(page) => self.move_pages.borrow_mut().push(page),
            FromHost::WantsMore { path, package, sum, wishes } => {
                self.wants.borrow_mut().push(Wants { path, package: *package, sum, wishes });
            }
            FromHost::Failed { addon, text, .. } => {
                if self.switched.borrow_mut().remove(&addon).is_some() {
                    self.gives_back_areas(&addon);
                }
                *self.failures.borrow_mut().entry(addon.clone()).or_default() += 1;
                self.failed.borrow_mut().push((addon, text));
            }
        }
        true
    }

    /// The host's own list, with the switches it has not heard of yet.
    fn heard(&self, mut addons: Vec<AddonState>) {
        self.confirmed.borrow_mut().clear();
        let (known, mut new) = (self.addons(), Vec::new());
        for addon in &mut addons {
            let id = &addon.package.id;
            let is_switched_on = self.switched.borrow().get(id) == Some(&true);
            if is_switched_on && !known.iter().any(|own| own.package.id == *id) {
                new.push(id.clone());
            }
            self.confirm(addon);
        }
        self.is_known.set(true);
        self.set_addons(addons);
        self.settle_picks();
        // Switched on before the app knew them, as at the end of an installation.
        for id in new {
            self.takes_free_areas(&id);
        }
    }

    /// How these stand by the host's word now; one that is not in the list came with none.
    fn stand(&self, changed: Vec<AddonState>) {
        let mut addons = self.addons().as_ref().clone();
        for now in changed {
            if let Some(own) = addons.iter_mut().find(|own| own.package.id == now.package.id) {
                own.stands(now);
                self.confirm(own);
            }
        }
        self.set_addons(addons);
        self.settle_picks();
    }

    /// Takes the host's word whether `addon` is on; a switch it has not heard of yet still counts.
    fn confirm(&self, addon: &mut AddonState) {
        let id = &addon.package.id;
        if addon.is_on {
            self.confirmed.borrow_mut().insert(id.clone());
        } else {
            self.confirmed.borrow_mut().remove(id);
        }
        let mut switched = self.switched.borrow_mut();
        if let Some(is_on) = switched.get(id).copied() {
            if addon.is_on == is_on {
                switched.remove(id);
                self.taken_by.borrow_mut().remove(id);
            }
            addon.is_on = is_on;
        }
    }

    /// Changes the add-on `id` as the list has it, before the host says so.
    fn change(&self, id: &str, change: impl FnOnce(&mut AddonState)) {
        let mut addons = self.addons().as_ref().clone();
        if let Some(addon) = addons.iter_mut().find(|addon| addon.package.id == id) {
            change(addon);
            self.set_addons(addons);
        }
    }

    /// Switches an add-on on or off. One that comes on gets the areas nobody has, and those of one that
    /// goes off go to the next one that waits for them ([`Pick`]).
    pub fn switch(&self, id: &str, is_on: bool) {
        self.switched.borrow_mut().insert(id.to_owned(), is_on);
        self.change(id, |addon| addon.is_on = is_on);
        if is_on {
            self.takes_free_areas(id);
        } else {
            self.leaves_its_areas(id);
        }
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
            // An `order` is among an add-on's own; the user's is that of the add-ons.
            let mut all: Vec<_> = addon.package.setup.contributions.iter().collect();
            all.sort_by_key(|own| own.order);
            added.extend(all.into_iter().map(|contribution| {
                let mut contribution = contribution.clone();
                // Also one that wishes none: it may do what a piece with a key does.
                let name = format!("{}/{}", addon.package.id, contribution.id);
                if let Some(key) = keys.get(&name) {
                    contribution.key.clone_from(key);
                }
                Rc::new(Added {
                    addon: addon.package.id.clone(),
                    addon_name: addon.package.name.clone(),
                    stamp: addon.stamp,
                    contribution,
                })
            }));
        }
        added
    }

    fn set_addons(&self, addons: Vec<AddonState>) {
        let added = self.gathered(&addons);
        // A view of an add-on that is off is gone at once.
        let is_off = |id: &str| !addons.iter().any(|own| own.is_on && own.package.id == id);
        self.close_all(|(addon, ..), _| is_off(addon));
        self.end_runs(&addons);
        *self.added.borrow_mut() = added;
        *self.hidden.borrow_mut() = hidden(&addons);
        self.settle_areas();
        let looks = looks::own(&addons, &self.looks.borrow());
        *self.looks.borrow_mut() = looks;
        *self.addons.borrow_mut() = Rc::new(addons);
    }

    /// The name the user knows an add-on by.
    fn name_of(&self, id: &str) -> String {
        let addons = self.addons();
        let own = addons.iter().find(|addon| addon.package.id == id);
        own.map_or(id, |addon| &addon.package.name).to_owned()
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

    /// Has the host keep the secrets the user typed for `addon`, by their names.
    pub fn keep_secrets(&self, addon: &str, values: Vec<(String, String)>) {
        self.link.send(ToHost::SetSecrets { addon: addon.to_owned(), values });
    }

    /// Says what goes on around the views, for looks that depend on it. Whether it is new.
    pub fn stand_in(&self, around: Around) -> bool {
        self.around.replace(around) != around
    }

    /// Has `by` watch every view that is drawn: for a program that shows an author their view.
    pub fn watch(&self, by: Rc<Probe>) {
        self.probe.replace(Some(by));
    }

    pub(crate) fn probe(&self) -> Option<Rc<Probe>> {
        self.probe.borrow().clone()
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

    /// The host is gone: its questions and its jobs are nobody's any more, and no add-on runs.
    pub fn forget_host(&self) {
        self.end_all_runs();
        self.asked.borrow_mut().clear();
        self.to_draw.borrow_mut().clear();
        self.waiting.borrow_mut().clear();
        self.cancelled.borrow_mut().clear();
        self.jobs.borrow_mut().clear();
        self.wants.borrow_mut().clear();
        self.forgets_last(|_| true);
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

    /// The host's last word on the move of clips, if it said one since the last call.
    pub fn take_move(&self) -> Option<MoveSaid> {
        self.moves.take()
    }

    /// The clips of the move that were asked for and came since the last call.
    pub fn take_move_pages(&self) -> Vec<MovePage> {
        self.move_pages.take()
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

    /// The user does not want to see a piece of an add-on, or does again: a contribution by its id, or
    /// its look ([`looks::OWN`]). It holds once the host has kept it, for the recorder too.
    pub fn hide(&self, addon: &str, piece: &str, is_hidden: bool) {
        let (addon, piece) = (addon.to_owned(), piece.to_owned());
        self.link.send(ToHost::HidePiece { addon, piece, is_hidden });
    }

    /// The user puts the add-ons in this order, by their ids; so stands what they have for one
    /// place. The host answers with its list.
    pub fn put_in_order(&self, order: Vec<String>) {
        self.link.send(ToHost::OrderAddons(order));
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
        self.settle_areas();
    }
}

/// What the user hid of these, by `<add-on>/<piece>`.
fn hidden(addons: &[AddonState]) -> Vec<String> {
    let of = |own: &AddonState| {
        let id = own.package.id.clone();
        own.hidden.clone().into_iter().map(move |piece| format!("{id}/{piece}"))
    };
    addons.iter().flat_map(of).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use backspin_contract::clip::Span;
    use backspin_contract::drawing::Drawing;
    use backspin_contract::link::{About, Cause, Condition};
    use backspin_contract::op::Op;
    use backspin_contract::package::{Package, Setup};
    use backspin_contract::place::{Content, Contribution, Does};
    use backspin_contract::view::{Kind, Node, Value};

    use super::*;
    use crate::limits;
    use crate::menu::Choice;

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

    /// Regression: an add-on that keeps what the user wrote about the last clip got the clips in any
    /// order when the player closed, and kept that of an older one.
    #[test]
    fn what_the_user_saw_last_closes_last() {
        let (host, places, added, _) = open_at(&Place::PlayerPanel);
        let see = |clip: u128| {
            places.begin_frame();
            places.show(&added, About::Clip(ClipId(clip)));
        };
        (1..=8).for_each(see);
        see(3);
        places.left(&[Place::PlayerPanel]);

        let said = host.said.borrow();
        let view_of = |clip: u128| {
            said.iter().find_map(|said| match said {
                ToHost::Show { view, about: About::Clip(own), .. } if own.0 == clip => Some(*view),
                _ => None,
            })
        };
        let closed = said.iter().filter_map(|said| match said {
            ToHost::Hide(view) => Some(Some(*view)),
            _ => None,
        });
        let wanted = [1, 2, 4, 5, 6, 7, 8, 3].map(view_of);
        assert_eq!(closed.skip(1).collect::<Vec<_>>(), wanted);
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
            let added = Added { addon, addon_name, stamp: 0, contribution };
            assert_eq!(places.show(&added, About::None), None);
            assert_eq!(kept.load("matches/page/").as_deref(), Some([].as_slice()));
        }
    }

    /// So that the wall stands at once at the next start, on the one line it showed last.
    #[test]
    fn of_the_lines_of_a_rail_the_last_one_is_kept_and_only_for_itself() {
        let (host, kept) = (ByHand::default(), InMemory::default());
        let places = |host: &ByHand| Places::new(Box::new(host.clone()), Box::new(kept.clone()));
        let contribution = Contribution::new("page", Place::Rail, "Matches");
        let (addon, addon_name) = ("matches".to_owned(), "Matches".to_owned());
        let added = Added { addon, addon_name, stamp: 0, contribution };
        let line = |key: &str| About::Shown(key.to_owned());
        let clips = |key: &str| Content::Clips { key: key.to_owned(), clips: vec![ClipId(1)] };
        let running = places(&host);
        for (view, key, content) in
            [(1, "aces", clips("aces")), (2, "best", clips("best")), (3, "gone", Content::Nothing)]
        {
            assert_eq!(running.show(&added, line(key)), None, "{key} is not kept yet");
            host.shows(ViewId(view), 1, encode(&content));
            running.begin_frame();
            assert_eq!(running.show(&added, line(key)).as_deref(), Some(&content));
        }
        let started = places(&ByHand::default());
        assert_eq!(started.show(&added, line("best")).as_deref(), Some(&clips("best")));
        assert_eq!(started.show(&added, line("aces")), None);
        assert_eq!(kept.0.borrow().len(), 1);
    }

    #[test]
    fn an_unchanged_view_answers_to_its_newest_revision() {
        let (host, places, added, view) = page();
        host.shows(view, 1, words("Today"));
        host.shows(view, 2, Vec::new());
        places.begin_frame();
        assert_eq!(title(&places.show(&added, About::None).unwrap()), "Today");
        places.act(&added, &About::None, 7, Value::None);
        let act =
            ToHost::Act { view, revision: 2, action: 7, value: Value::None, cause: Cause::User };
        assert_eq!(host.said.borrow().last(), Some(&act));
    }

    /// What is gone by the time the user picks it does nothing, and they are told.
    #[test]
    fn a_pick_in_a_menu_goes_to_the_answer_the_user_read_or_nowhere() {
        let (host, places, added, view) = page();
        let whose = added.whose(About::None);
        assert!(places.answer_of(&whose).is_none(), "nothing is said yet");
        let answers = |revisions: std::ops::RangeInclusive<u64>| {
            for revision in revisions {
                host.shows(view, revision, words(&format!("The {revision}.")));
            }
            places.begin_frame();
            places.answer_of(&whose).unwrap()
        };
        let picks = |choice: &Choice| {
            places.choose(choice);
            let said = host.said.borrow_mut().pop();
            let was_sent = match said {
                Some(ToHost::Act { revision, action: 7, .. }) => Some(revision),
                Some(ToHost::Run(_)) => Some(0),
                _ => None,
            };
            (was_sent, places.take_failed().len())
        };
        let of = |answer| Choice { whose: whose.clone(), entry: Some((answer, 7)) };
        let (content, first) = answers(1..=1);
        assert_eq!(title(&content), "The 1.");
        answers(2..=8);
        assert_eq!(picks(&of(first)), (Some(1), 0), "what was read, not what came later");
        answers(9..=9);
        assert_eq!(picks(&of(first)), (None, 1), "the add-on knows no more what it meant");

        let (_, last) = answers(10..=10);
        let mut addons = places.addons().to_vec();
        addons[0].condition = Condition::Stopped("it broke".to_owned());
        host.next.borrow_mut().push_back(FromHost::Addons(addons.clone()));
        places.begin_frame();
        assert_eq!(picks(&of(last)), (None, 1), "it broke while the menu stood open");
        addons[0].condition = Condition::Working;
        host.next.borrow_mut().push_back(FromHost::Addons(addons));
        let (_, now) = answers(11..=11);
        assert_eq!(picks(&of(last)), (None, 1), "it runs again and is another one");
        assert_eq!(picks(&of(now)), (Some(11), 0));

        let runs = Choice { whose: whose.clone(), entry: None };
        assert_eq!(picks(&runs), (Some(0), 0));
        let told = |change: &dyn Fn(&mut AddonState)| {
            let mut addons = places.addons().to_vec();
            change(&mut addons[0]);
            host.next.borrow_mut().push_back(FromHost::Addons(addons));
            places.begin_frame();
        };
        told(&|own| own.hidden = vec!["page".to_owned()]);
        assert_eq!(picks(&runs), (None, 1), "the user hid it");
        told(&|own| own.hidden = Vec::new());
        told(&|own| own.condition = Condition::Paused("too often".to_owned()));
        assert_eq!(picks(&runs), (None, 1), "it would not start");
        told(&|own| (own.condition, own.stamp) = (Condition::Working, 2));
        let read =
            Choice { whose: places.at(&Place::Page, None)[0].whose(About::None), entry: None };
        assert_eq!((picks(&runs), picks(&read)), ((None, 1), (Some(0), 0)), "another package");
        places.switch("matches", false);
        assert_eq!((picks(&runs), picks(&of(now))), ((None, 1), (None, 1)), "it is off");
    }

    #[test]
    fn a_page_that_decides_whether_it_is_there_stands_once_it_said_so() {
        let (host, places, added, _) = page();
        let is_there = |added: &Added| places.stands(added, &About::None);
        assert!(is_there(&added), "one that never said it would decide");
        let mut contribution = added.contribution.clone();
        contribution.does = Does::Asks;
        let added = Added { contribution, ..added.as_ref().clone() };
        assert!(!is_there(&added));
        let asked = host.said.borrow().last().cloned();
        let Some(ToHost::Show { view, about, .. }) = asked else { panic!("it is asked") };
        assert_eq!(about, About::Whether(Box::default()));
        host.shows(view, 1, encode(&Content::View(Node::default())));
        places.begin_frame();
        assert!(is_there(&added));
        host.shows(view, 2, encode(&Content::Nothing));
        places.begin_frame();
        assert!(!is_there(&added), "its last match was deleted");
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
        let act =
            ToHost::Act { view, revision: 6, action: 7, value: Value::None, cause: Cause::User };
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

    /// A stretch of a layer's frames is large, and the page counts few frames while a clip plays.
    #[test]
    fn a_stretch_that_came_needs_no_other_frame_and_closes_long_before_other_views_do() {
        let (host, places, added, page) = page();
        let stretch = About::Frames {
            clip: ClipId(1),
            from: Span(0),
            step_us: 16_666,
            count: 30,
            surface: 0,
            drawn: Blob::default(),
        };
        assert_eq!(places.show(&added, stretch.clone()), None);
        let asked = host.said.take().into_iter().find_map(|said| match said {
            ToHost::Show { view, about, .. } if about == stretch => Some(view),
            _ => None,
        });
        let frames = Content::Frames(vec![Drawing::new(1.0, 1.0); 30]);
        host.shows(asked.expect("it is asked for"), 1, encode(&frames));
        assert!(!places.begin_frame(), "the frame that takes it draws it");
        assert_eq!(places.show(&added, stretch).as_deref(), Some(&frames));
        let closed = |frames: u64| {
            (0..frames).for_each(|_| _ = places.begin_frame());
            let said = host.said.take().into_iter();
            let hidden = said.filter_map(|said| match said {
                ToHost::Hide(view) => Some(view),
                _ => None,
            });
            hidden.collect::<Vec<_>>()
        };
        assert_eq!(closed(KEEP_STRETCHES), [], "the next pass may want it again");
        assert_eq!(closed(1), [asked.expect("as above")]);
        assert_eq!(closed(KEEP_FRAMES), [page]);
    }

    /// The host says how one add-on stands: its package stays, the others stay as they are, and a
    /// switch of another one that the host has not heard of yet neither turns back nor counts.
    #[test]
    fn a_word_of_one_add_on_leaves_the_others_and_every_package_as_they_were() {
        let (host, places, ..) = page();
        let mut addons = places.addons().to_vec();
        let mut other = addons[0].clone();
        other.package.id = "other".to_owned();
        addons.push(AddonState { is_on: false, ..other });
        host.next.borrow_mut().push_back(FromHost::Addons(addons));
        places.begin_frame();
        let package = places.addons()[0].package.clone();
        places.switch("other", true);

        let stands = |id: &str, is_on, condition| {
            let package = Package { id: id.to_owned(), ..Package::default() };
            let now = AddonState { package, is_on, condition, ..AddonState::default() };
            host.next.borrow_mut().push_back(FromHost::Stand(vec![now]));
            places.begin_frame();
            places.addons().iter().map(|own| own.is_on).collect::<Vec<_>>()
        };
        let fault = Condition::Stopped("it trapped".to_owned());
        assert_eq!(stands("matches", true, fault.clone()), [true, true]);
        assert_eq!(places.addons()[0].condition, fault);
        assert_eq!(places.addons()[0].package, package);
        assert!(!places.is_confirmed_on("other") && places.is_switching());
        assert_eq!(places.at(&Place::Page, None).len(), 2, "both pages are there");

        assert_eq!(stands("other", true, Condition::Working), [true, true]);
        assert!(places.is_confirmed_on("other") && !places.is_switching());
        assert_eq!(stands("matches", false, Condition::Resting), [false, true]);
        assert!(!places.is_confirmed_on("matches"));
        assert_eq!(stands("nobody", true, Condition::Working), [false, true]);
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

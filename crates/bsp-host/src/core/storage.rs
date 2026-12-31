//! The storages of add-ons in the host: who says where clips go, whether the user lets them go
//! there, and the engine that moves them (`bsp_storage::storage`), one for each add-on that is
//! a storage.
//!
//! - **The place is a view the host itself keeps open** ([`STORAGE`]): it is asked at every start
//!   of the add-on, and again whenever it answers something else. The last answer stays when the
//!   add-on ends by itself, so clips go on; it goes when the user switches the add-on off.
//! - **Clips go only where the user said yes to**, once per add-on and place; to a storage of ours
//!   by setting it up, for it says nothing else than what stands on its page. A place is what the
//!   add-on named and a fingerprint of the secrets it needs: another bucket or other keys are
//!   another place. Until the yes the place is closed, and those clips that lie there still play.
//!   A no holds until the user checks the place or tries again on the add-on's page.
//! - **An add-on that signs addresses** is asked through its interface like by any other add-on,
//!   and an address counts only when its host is one the add-on may reach ([`Signer`]).
//! - **An engine ends with the host, or when its add-on is removed.** While the add-on is off it
//!   holds nothing but a thread that sleeps. It outlives a start of the add-on, and the package:
//!   another version of it, or the same loaded again, is bound to the engine that is there
//!   ([`Ties`]), so an open page hears how the clips go on.
//! - **It is up by its own word alone** ([`Kept::is_up`]): each start of an engine has a number
//!   (`bsp_storage::storage::Start`), and one that is ending while the user switches the add-on on
//!   again says nothing about the next.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, SyncSender, sync_channel};
use std::sync::{Arc, PoisonError, RwLock};

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, FromHost};
use backspin_contract::message::{Changed, ToAddon, ViewId};
use backspin_contract::op::{Fault, FaultKind, host_of};
use backspin_contract::package::{Entered, Package, Permission};
use backspin_contract::place::{Content, Place};
use backspin_contract::storage::{Making, SIGNS, Storage as Said, StorageOp, StorageState, Target};
use backspin_contract::{Blob, answer, decode};
use bsp_cloud::secret::Secret;
use bsp_cloud::wait::StopSignal;
use bsp_i18n::t;
use bsp_ipc::{default_pipe_name, storage_instance, storage_pipe_name};
use bsp_model::addon::AddonId;
use bsp_model::time::{Clock, QpcClock};
use bsp_storage::copies::hands::{FilmStrip, film_strip};
use bsp_storage::export::{Exporter, Program};
use bsp_storage::pacing::Pacing;
use bsp_storage::storage::{Asked, AsksConnection, DrawsLayers, Ground, Signs, Start, Storage};
use bsp_store::packages::{name_in_sidecars, title_of};

use super::asks::{Ask, Asker};
use super::interfaces::Caller;
use super::operations::Doing;
use super::{Core, Event, Untold};
use crate::keep::Keep;
use crate::library::fault;
use crate::net::http::print_of;
use crate::permission::{self, Hosts};
use crate::runner::mail::Letter;
use crate::takeover;
use crate::work::{Cancel, Key, Work};

/// What a call says that nobody answers any more.
const GONE: &str = "Backspin ends";

/// The view a storage's place is asked with. The app's views count from one.
pub(crate) const STORAGE: ViewId = ViewId(0);

/// What an add-on's storage does at the moment, for its questions.
pub(crate) type Stored = Arc<RwLock<Option<StorageState>>>;

/// What the storages of add-ons run on; a test has a clock and pipes of its own.
#[derive(Clone)]
pub struct Storages {
    pub clock: Arc<dyn Clock>,
    pub pacing: Pacing,
    /// The recorder's pipe, for its word on games.
    pub recorder_pipe: String,
    /// Stands behind an add-on's id in the names of its pipes; empty for the user's.
    pub named: String,
    /// Makes the files of public links (`bsp_storage::storage`), and their preview strips.
    pub exporter: Arc<dyn Exporter>,
    pub film_strip: FilmStrip,
    pub connection: AsksConnection,
}

impl Storages {
    /// Those of this user and profile; `recorder` is the program that writes videos.
    pub fn of_user(recorder: PathBuf) -> io::Result<Self> {
        Ok(Self {
            clock: Arc::new(QpcClock),
            pacing: Pacing::real(),
            recorder_pipe: default_pipe_name()?,
            named: String::new(),
            exporter: Arc::new(Program(recorder)),
            film_strip,
            connection: bsp_cloud::connection,
        })
    }
}

/// The storage of one add-on.
pub(super) struct Kept {
    storage: Storage,
    ties: Arc<RwLock<Ties>>,
    /// How it goes, for every start of the add-on.
    stored: Stored,
    said: Option<Said>,
    /// The engine that looks after what the add-on said last.
    start: Option<Start>,
    /// That one said that it runs: the app reaches it.
    is_up: bool,
    /// The place the user is asked about, with the question's number.
    asked: Option<(u64, String)>,
    /// The place the user said no to.
    refused: Option<String>,
}

/// The add-on as its storage's threads know it; another package takes its place here.
struct Ties {
    package: Arc<Package>,
    refused: Arc<RwLock<Vec<Permission>>>,
    keep: Arc<Keep>,
}

impl Ties {
    fn of(own: &super::Own) -> Self {
        Self {
            package: Arc::clone(&own.package),
            refused: Arc::clone(&own.refused),
            keep: Arc::clone(&own.keep),
        }
    }

    /// What the user calls the storage, in the language they read now.
    fn title(ties: &RwLock<Self>, language: &RwLock<String>) -> String {
        let package = Arc::clone(&ties.read().unwrap_or_else(PoisonError::into_inner).package);
        let language = language.read().unwrap_or_else(PoisonError::into_inner).clone();
        title_of(&package.in_language(&language)).to_owned()
    }
}

/// The place clips would go to: what it is known by, and how the user reads it.
struct Where {
    key: String,
    to: String,
}

/// What the user reads of the place of a storage that signs its addresses: the hosts it may send to.
/// Only one of ours goes by its name there; anybody can call itself so.
fn hosts_of(own: &super::Own) -> Option<String> {
    if own.found.is_ours {
        return None;
    }
    let mut hosts: Vec<&str> = Vec::new();
    for wish in &own.package.setup.permissions {
        if let Permission::Internet(host) = &wish.permission
            && !own.choice.refused.contains(&wish.permission)
            && !hosts.contains(&host.as_str())
        {
            hosts.push(host);
        }
    }
    hosts.sort_unstable();
    Some(hosts.join(", "))
}

/// Where `target` leads; `None` while something of it is still missing, which the engine says. Where
/// the add-on signs addresses the user reads `hosts` and says yes to those and no other, or
/// `name` for one of ours.
fn place_of(target: &Target, (name, hosts): (&str, Option<&str>), keep: &Keep) -> Option<Where> {
    let print = |names: &[&String]| {
        let secrets = names.iter().map(|name| keep.secret(name).ok().flatten());
        let secrets: Option<Vec<_>> = secrets.collect();
        Some(print_of(secrets?.iter().map(Secret::expose)))
    };
    match target {
        Target::S3(own) => {
            let (endpoint, bucket) = (own.endpoint.trim(), own.bucket.trim());
            if endpoint.is_empty() || bucket.is_empty() {
                return None;
            }
            let print = print(&[&own.key_id, &own.key])?;
            let host = host_of(endpoint).unwrap_or_else(|| endpoint.to_owned());
            Some(Where {
                key: format!("s3 {endpoint} {bucket}#{print}"),
                to: format!("{bucket}, {host}"),
            })
        }
        Target::Folder(own) => {
            let path = own.path.trim();
            let print = if own.signs_in() { print(&[&own.password])? } else { String::new() };
            let place = Where { key: format!("folder {path}#{print}"), to: path.to_owned() };
            (!path.is_empty()).then_some(place)
        }
        Target::Signed(own) => {
            let hosts_known = hosts.map(|hosts| format!("#{}", print_of([hosts].into_iter())));
            let key = format!("signed {}{}", own.account, hosts_known.unwrap_or_default());
            let place = Where { key, to: hosts.unwrap_or(name).to_owned() };
            (!own.account.is_empty() && hosts != Some("")).then_some(place)
        }
    }
}

/// An add-on that signs addresses, as the engine reaches it.
struct Signer {
    addon: String,
    ties: Arc<RwLock<Ties>>,
    events: Sender<Event>,
    /// The host ends: nobody answers any more.
    is_over: Arc<AtomicBool>,
}

impl Signs for Signer {
    fn call(&self, method: &str, args: Blob, answer: SyncSender<Result<Blob, Fault>>) {
        let (addon, method, own) = (self.addon.clone(), method.to_owned(), answer.clone());
        let is_sent = self.events.send(Event::Sign { addon, method, args, answer }).is_ok();
        if !is_sent || self.is_over.load(Ordering::SeqCst) {
            nobody(&own);
        }
    }

    fn may_reach(&self, host: &str) -> bool {
        let own = self.ties.read().unwrap_or_else(PoisonError::into_inner);
        let refused = own.refused.read().unwrap_or_else(PoisonError::into_inner);
        let address = format!("https://{host}");
        Hosts::of(&own.package, &refused).check(&Entered::new(), &address).is_ok()
    }

    fn home(&self) -> String {
        let own = self.ties.read().unwrap_or_else(PoisonError::into_inner);
        let mut hosts = own.package.setup.permissions.iter().filter_map(|wish| {
            let Permission::Internet(host) = &wish.permission else { return None };
            (!host.starts_with('*')).then(|| format!("https://{host}"))
        });
        hosts.next().unwrap_or_default()
    }
}

/// What add-ons draw over a clip, asked of the app from a storage's thread
/// (`bsp_storage::storage::DrawsLayers`).
fn layers(events: Sender<Event>, is_over: Arc<AtomicBool>) -> DrawsLayers {
    Arc::new(move |clip, file, stop| {
        let (answer, heard) = sync_channel(2);
        let (own, clip) = (answer.clone(), backspin_contract::clip::ClipId(clip.as_u128()));
        let is_sent = events.send(Event::Draw { clip, file: file.to_owned(), answer }).is_ok();
        if !is_sent || is_over.load(Ordering::SeqCst) {
            nobody(&own);
        }
        let (events, file) = (events.clone(), file.to_owned());
        stop.on_stop(move || {
            nobody(&own);
            // The host ends when nobody hears it.
            let _ending = events.send(Event::DrawNoMore(file));
        });
        let said = heard.recv().unwrap_or_else(|_| Err(fault(FaultKind::Unreachable, GONE)))?;
        decode(&said.0).map_err(|error| fault(FaultKind::Failed, error.to_string()))
    })
}

pub(super) fn nobody(answer: &SyncSender<Result<Blob, Fault>>) {
    // It has room for the add-on's answer and for this one; the first counts.
    let _hung_up = answer.try_send(Err(fault(FaultKind::Unreachable, GONE)));
}

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for storages")]
impl Core {
    /// Gives the storages that are not `done` what the user had before them. `new` are the add-ons
    /// nobody chose anything about yet.
    pub(super) fn take_over(&mut self, new: &[String], done: &BTreeSet<String>) {
        if self.parts.storages.is_none() {
            return;
        }
        let mut is_saved = true;
        for id in takeover::STORAGES.map(str::to_owned) {
            let Some(own) = self.addons.get_mut(&id).filter(|_| !done.contains(&id)) else {
                continue;
            };
            // The user set it up since the attempt that failed.
            if !new.contains(&id) && takeover::is_set_up(&id, &own.keep) {
                self.taken.insert(id);
                continue;
            }
            match takeover::take_over(&id, &self.parts.paths, &own.keep) {
                Ok(Some(is_on)) => {
                    own.choice.is_on = own.choice.is_on.or(Some(is_on));
                    tracing::info!("{id} goes on where the program before it was");
                    self.taken.insert(id);
                    is_saved = false;
                }
                Ok(None) => _ = self.taken.insert(id),
                Err(error) => tracing::error!("What {id} knew before was not read: {error}"),
            }
        }
        if !is_saved {
            self.save_choices();
        }
    }

    /// The add-on `id` has another package, or the same loaded again: its storage goes by that
    /// one from now on, and that one hears how it goes.
    pub(super) fn bind_storage(&mut self, id: &str) {
        let Some(own) = self.addons.get_mut(id) else { return };
        let Some(kept) = self.storages.get_mut(id) else { return };
        own.stored = Arc::clone(&kept.stored);
        *kept.ties.write().unwrap_or_else(PoisonError::into_inner) = Ties::of(own);
        if !own.found.is_storage() {
            kept.said = None;
        }
        self.settle(id);
    }

    /// The question every start of a storage begins with.
    pub(super) fn storage_letter(&self, package: &Package) -> Option<Letter> {
        self.parts.storages.as_ref()?;
        let own = package.setup.contributions.iter().find(|own| own.place == Place::Storage)?;
        let (view, contribution) = (STORAGE, own.id.clone());
        Some(Letter::Show { view, contribution, about: About::None, is_again: false })
    }

    /// An add-on said where its clips go.
    pub(super) fn declared(&mut self, id: &str, content: &Blob) {
        let said = match decode::<Content>(&content.0) {
            Ok(Content::Storage(own)) => Some(*own),
            _ => None,
        };
        if said.is_none() && !self.storages.contains_key(id) {
            return;
        }
        let Some(kept) = self.kept(id) else { return };
        if kept.said != said {
            kept.said = said;
            self.settle(id);
            self.untold = self.untold.max(Untold::Stand);
        }
    }

    /// The name clips know the copies in the storage of `id` by, while its engine runs.
    pub(super) fn stores_as(&self, id: &str) -> Option<String> {
        self.storages.get(id).filter(|kept| kept.is_up && kept.said.is_some())?;
        Some(name_in_sidecars(id).to_owned())
    }

    /// The storage of the add-on `id`, which is made for the first thing it is needed for.
    fn kept(&mut self, id: &str) -> Option<&mut Kept> {
        if self.going.contains(id) {
            return None;
        }
        if !self.storages.contains_key(id) {
            let own = self.addons.get(id)?;
            let (ties, stored) = (Arc::new(RwLock::new(Ties::of(own))), Arc::clone(&own.stored));
            let storage = match self.new_storage(id, &ties, &stored)? {
                Ok(storage) => storage,
                Err(error) => {
                    tracing::error!("The storage of {id} did not start: {error}");
                    return None;
                }
            };
            let (said, asked, refused) = (None, None, None);
            let (start, is_up) = (None, false);
            let kept = Kept { storage, ties, stored, said, start, is_up, asked, refused };
            self.storages.insert(id.to_owned(), kept);
        }
        self.storages.get_mut(id)
    }

    fn new_storage(
        &self,
        id: &str,
        ties: &Arc<RwLock<Ties>>,
        stored: &Stored,
    ) -> Option<io::Result<Storage>> {
        let storages = self.parts.storages.clone()?;
        let events = self.parts.events.clone();
        let (stored, secrets) = (Arc::clone(stored), Arc::clone(ties));
        let (titled, language) = (Arc::clone(ties), Arc::clone(&self.parts.shared.language));
        let signer = Signer {
            addon: id.to_owned(),
            ties: Arc::clone(ties),
            events: events.clone(),
            is_over: Arc::clone(&self.is_ending),
        };
        let draws = layers(events.clone(), Arc::clone(&self.is_ending));
        let librarian = self.parts.librarian.clone();
        let in_sidecars = name_in_sidecars(id);
        let named = format!("{in_sidecars}{}", storages.named);
        let addon = id.to_owned();
        let limits = self.parts.shared.world.limits.clone();
        let alive = self.parts.shared.alive.clone();
        let ground = || -> io::Result<Ground> {
            let none = || io::Error::new(io::ErrorKind::InvalidInput, "its id is none for clips");
            Ok(Ground {
                id: AddonId::new(in_sidecars).ok_or_else(none)?,
                title: Arc::new(move || Ties::title(&titled, &language)),
                paths: self.parts.paths.clone(),
                library: Arc::clone(&self.parts.catalogue),
                clock: storages.clock,
                pacing: storages.pacing,
                recorder_pipe: storages.recorder_pipe,
                app_pipe: storage_pipe_name(&named)?,
                instance: storage_instance(&named)?,
                secret: Arc::new(move |name| {
                    let own = secrets.read().unwrap_or_else(PoisonError::into_inner);
                    let keep = Arc::clone(&own.keep);
                    drop(own);
                    keep.secret(name)
                }),
                signs: Arc::new(signer),
                exporter: storages.exporter,
                film_strip: storages.film_strip,
                limits,
                connection: storages.connection,
                layers: draws,
                tell: Arc::new(move |start, state| {
                    let (addon, is_up) = (addon.clone(), state.is_some());
                    *stored.write().unwrap_or_else(PoisonError::into_inner) =
                        Some(state.unwrap_or_default());
                    let _ending = events.send(Event::Stored { addon, start, is_up });
                }),
                board: Arc::clone(&self.board),
                changed: Arc::new(move |clip| {
                    librarian.look(vec![backspin_contract::clip::ClipId(clip.as_u128())]);
                }),
                alive,
            })
        };
        Some(ground().and_then(Storage::new))
    }

    /// Hands the engine what the add-on said last, with the user's word on it (module doc).
    fn settle(&mut self, id: &str) {
        let Some(own) = self.addons.get(id) else { return };
        let Some(kept) = self.storages.get(id) else { return };
        let Some(mut said) = kept.said.clone() else {
            self.declare(id, None);
            return self.ask_about(id, None);
        };
        let may = |asked| permission::allow(&own.package, &own.choice.refused, &asked).is_ok();
        let is_allowed = may(Permission::Storage) && may(Permission::SendClips);
        let hosts = hosts_of(own);
        let place = place_of(&said.target, (&said.name, hosts.as_deref()), &own.keep);
        let place = place.filter(|_| is_allowed);
        // Where a storage of ours goes the user said on its own page.
        let is_answered =
            |place: &Where| own.found.is_ours || own.choice.destinations.contains(&place.key);
        let unasked = place.filter(|place| !is_answered(place));
        let is_refused = kept.refused.is_some()
            && kept.refused.as_ref() == unasked.as_ref().map(|place| &place.key);
        let closed = match &unasked {
            _ if !is_allowed => Some(t!("storage.not_allowed")),
            Some(_) if is_refused => Some(t!("storage.refused")),
            Some(_) => Some(t!("storage.asks")),
            None => None,
        };
        if let Some(why) = closed {
            said.closed = Some(why.to_owned());
        }
        self.declare(id, Some(said));
        self.ask_about(id, unasked.filter(|_| !is_refused));
    }

    /// Hands `said` to the engine of `id`. Where another one takes over, nobody reaches it yet.
    fn declare(&mut self, id: &str, said: Option<Said>) {
        let Some(kept) = self.storages.get_mut(id) else { return };
        let start = kept.storage.declare(said);
        if kept.start != start {
            kept.start = start;
            if std::mem::take(&mut kept.is_up) {
                self.untold = self.untold.max(Untold::Stand);
            }
        }
    }

    /// Asks the user about `place`, unless that is asked already; a question about another one
    /// closes. Without a window the question waits for one.
    fn ask_about(&mut self, id: &str, place: Option<Where>) {
        let key = place.as_ref().map(|place| &place.key);
        let Some(kept) = self.storages.get_mut(id) else { return };
        if key.is_some() && kept.asked.as_ref().map(|(_, own)| own) == key {
            return;
        }
        if let Some((ask, _)) = kept.asked.take() {
            self.close_ask(ask);
        }
        let (Some(Where { key, to }), Some(client)) = (place, self.window(None)) else { return };
        let ask = self.next_number();
        if let Some(kept) = self.storages.get_mut(id) {
            kept.asked = Some((ask, key));
        }
        self.asks.insert(ask, Ask { asker: Asker::Place(id.to_owned()), client });
        self.ask_whether(client, ask, id, (Vec::new(), 0), to);
    }

    /// The user's word on the place of the storage `id`.
    pub(super) fn may_store(&mut self, id: &str, is_yes: bool) {
        let kept = self.storages.get_mut(id);
        let Some((_, key)) = kept.and_then(|kept| kept.asked.take()) else { return };
        if is_yes {
            if let Some(own) = self.addons.get_mut(id) {
                own.choice.destinations.insert(key);
                self.save_choices();
            }
        } else if let Some(kept) = self.storages.get_mut(id) {
            kept.refused = Some(key);
        }
        self.settle(id);
    }

    /// The window that was asked is gone: another one is asked, or the next that comes.
    pub(super) fn unasked(&mut self, id: &str) {
        if let Some(kept) = self.storages.get_mut(id) {
            kept.asked = None;
        }
        self.settle(id);
    }

    /// A window is there: it is asked what waited for one.
    pub(super) fn ask_what_waits(&mut self) {
        let ids: Vec<String> = self.storages.keys().cloned().collect();
        for id in ids {
            self.settle(&id);
        }
    }

    /// The user gave or removed a secret of the add-on, or a permission.
    pub(super) fn storage_changed(&mut self, id: &str) {
        self.settle(id);
        if let Some(kept) = self.storages.get(id) {
            kept.storage.secrets_changed();
        }
    }

    /// The user switched the add-on off, or it is gone.
    pub(super) fn no_storage(&mut self, id: &str) {
        if let Some(kept) = self.storages.get_mut(id) {
            (kept.said, kept.refused) = (None, None);
            self.settle(id);
            self.untold = self.untold.max(Untold::Stand);
        }
    }

    /// The add-on `id` is removed: its storage ends, and says so with [`Event::StorageGone`].
    pub(super) fn end_storage(&mut self, id: &str) {
        let Some(kept) = self.storages.remove(id) else { return };
        self.going.insert(id.to_owned());
        let (events, own) = (self.parts.events.clone(), id.to_owned());
        // It ends once what is on its way hangs up, which may wait for a word of this thread.
        self.lanes.quick.run(id, move || {
            drop(kept);
            let _ending = events.send(Event::StorageGone(own));
        });
    }

    pub(super) fn storage_gone(&mut self, id: &str) {
        self.going.remove(id);
        self.clear_away(id);
        self.untold = self.untold.max(Untold::Stand);
        // It was installed again meanwhile: only now can it have a storage of its own.
        let Some(own) = self.addons.get(id) else { return };
        if let (Some(up), Some(letter)) = (&own.up, self.storage_letter(&own.package)) {
            up.mail.send(letter);
        }
    }

    /// Does what an add-on asks of its storage.
    pub(super) fn storage_op(&mut self, key: Key, op: StorageOp) {
        // A no is taken back by the user alone: by a click that looks or tries again.
        if self.is_waited_for()
            && matches!(op, StorageOp::Check | StorageOp::TryAgain)
            && let Some(kept) = self.storages.get_mut(&key.addon)
            && kept.refused.take().is_some()
        {
            self.settle(&key.addon);
        }
        if !self.storages.contains_key(&key.addon) {
            let text = t!("storage.no_place");
            return self.answer(&key, Err(fault(FaultKind::Failed, text)));
        }
        let (cancel, stop) = (Arc::<Cancel>::default(), Arc::new(StopSignal::new()));
        self.doing(&key, Doing::Work(Arc::clone(&cancel)));
        let Some(kept) = self.storages.get(&key.addon) else { return };
        let events = self.parts.events.clone();
        let library = self.parts.shared.library.clone();
        let work = Work::new(key.clone(), Arc::clone(&cancel), events.clone(), library);
        let stopped = Arc::clone(&stop);
        work.on_cancel(move || stopped.stop());
        let told = Arc::new(move |own: Making| work.progress(answer::MAKING, &own));
        let answer = Box::new(move |result| {
            let _ending = events.send(Event::Finished { key, result });
        });
        kept.storage.ask(op, Asked { told, stop, answer });
    }

    /// The engine `start` has another state to tell.
    pub(super) fn stored(&mut self, id: &str, start: Start, is_up: bool) {
        if let Some(kept) = self.storages.get_mut(id)
            && kept.start == Some(start)
            && std::mem::replace(&mut kept.is_up, is_up) != is_up
        {
            self.untold = self.untold.max(Untold::Stand);
        }
        if let Some(up) = self.addons.get(id).and_then(|own| own.up.as_ref()) {
            up.mail.send(Letter::Message(ToAddon::Changed(Changed::Storage)));
        }
    }

    /// The engine wants an address or something else the add-on's service does.
    pub(super) fn sign(
        &mut self,
        id: &str,
        method: String,
        args: Blob,
        answer: SyncSender<Result<Blob, Fault>>,
    ) {
        let caller = Caller::Storage(answer);
        let provides = |own: &super::Own| own.package.setup.provides.iter().any(|own| own == SIGNS);
        if self.addons.get(id).is_some_and(provides) {
            return self.ask_addon(caller, id, SIGNS.to_owned(), method, args, 0);
        }
        let text = "This add-on signs no addresses";
        self.returned(caller, Err(fault(FaultKind::Failed, text)));
    }

    /// Has the app draw the layers of `clip` into `file` for a storage that waits.
    pub(super) fn draw(
        &mut self,
        clip: ClipId,
        file: PathBuf,
        answer: SyncSender<Result<Blob, Fault>>,
    ) {
        let Some(client) = self.window(None) else {
            let text = t!("storage.no_window");
            let _hung_up = answer.try_send(Err(fault(FaultKind::Unreachable, text)));
            return;
        };
        let (ask, path) = (self.next_number(), file.display().to_string());
        self.asks.insert(ask, Ask { asker: Asker::Layers(file, answer), client });
        self.send(client, &FromHost::Draw { ask, clip, file: path });
    }

    /// The storage that asked for `file` waits no longer.
    pub(super) fn draw_no_more(&mut self, file: &Path) {
        let is_it = |own: &Ask| matches!(&own.asker, Asker::Layers(own, _) if own == file);
        let ask = self.asks.iter().find_map(|(ask, own)| is_it(own).then_some(*ask));
        if let Some(ask) = ask {
            self.close_ask(ask);
        }
    }

    /// Ends every storage; `events` is what may still wait for an answer.
    pub(super) fn end_storages(&mut self, events: &std::sync::mpsc::Receiver<Event>) {
        // From here on every call hears that nobody answers, those that wait too.
        self.is_ending.store(true, Ordering::SeqCst);
        while let Ok(event) = events.try_recv() {
            if let Event::Sign { answer, .. } | Event::Draw { answer, .. } = event {
                nobody(&answer);
            }
        }
        for ask in self.asks.values() {
            if let Asker::Layers(_, answer) = &ask.asker {
                nobody(answer);
            }
        }
        // The move first: it uses them, and goes on with the next host.
        self.carrier = None;
        self.storages.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use backspin_contract::encode;

    use super::*;

    #[test]
    fn a_storage_waits_for_the_layers_until_the_app_answers_it_stops_or_backspin_ends() {
        let (events, heard) = channel();
        let is_over = Arc::new(AtomicBool::new(false));
        let layers = layers(events, Arc::clone(&is_over));
        let (id, file) = (bsp_model::ids::ClipId::from_u128(7), Path::new("layers.bin"));
        let stop = StopSignal::default();
        std::thread::scope(|scope| {
            let waits = scope.spawn(|| layers(id, file, &stop));
            let Ok(Event::Draw { clip, file: at, answer }) = heard.recv() else { panic!("asked") };
            assert_eq!((clip, at.as_path()), (ClipId(7), file));
            answer.send(Ok(Blob(encode(&true)))).unwrap();
            assert_eq!(waits.join().unwrap(), Ok(true));

            let waits = scope.spawn(|| layers(id, file, &stop));
            let Ok(Event::Draw { answer: _asked, .. }) = heard.recv() else { panic!("asked") };
            stop.stop();
            assert_eq!(waits.join().unwrap().unwrap_err().kind, FaultKind::Unreachable);
            let is_told = |event| matches!(event, Event::DrawNoMore(own) if own == file);
            assert!(heard.iter().take(2).any(is_told), "the app draws for nobody");
        });
        is_over.store(true, Ordering::SeqCst);
        let gone = layers(id, file, &StopSignal::default());
        assert_eq!(gone.unwrap_err().kind, FaultKind::Unreachable, "nobody answers any more");
    }
}

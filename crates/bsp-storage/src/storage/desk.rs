//! An add-on's place on the control thread (`crate::copies::Desk`), made of nothing but what the
//! add-on said.
//!
//! - **The gates**, in order: the add-on has the place open, it is set up, its secrets are there,
//!   its test passed.
//! - **The test** runs on a thread of its own, once no copy is on its way: when the place or a
//!   secret is new, and whenever the add-on asks. An add-on that signs its addresses is asked
//!   whether its service answers.
//! - **A place without room** lets no further clip start. The copies go on when the add-on says
//!   that something changed about its space, and are tried again every [`AGAIN`].
//! - **Clips that are missing here** ([`missing`]) are looked for when the add-on asks. A place the
//!   add-on signs in to is looked at by itself too, after the first test that passes and whenever
//!   the account is another. One look runs at a time, on a thread of its own.
//! - **The files of public links** ([`links`], `sharing`) are made on a thread each, as long as somebody
//!   waits for them; those no link plays any more go on another, one round at a time.
//! - **How it goes** ([`StorageState`]) is made once a round; the host hears it when it is another
//!   one (`crate::uploads::overview::Drawn`).

use std::sync::{Arc, Mutex, PoisonError, Weak};

use backspin_contract::clip::{Time, mins, secs};
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::storage::{
    self as said, Bringing, Brought, Check, Doing, Failed, StorageOp, StorageState, Target as Said,
    Upload,
};
use backspin_contract::{Blob, answer};
use bsp_cloud::gate::WaitReason;
use bsp_cloud::settings::{AfterUpload, LineMeasurement, NetworkLimits, TargetCheck};
use bsp_cloud::target::Target;
use bsp_cloud::transfer::sweep_leftovers;
use bsp_cloud::wait::StopSignal;
use bsp_cloud::{CloudSettings, TargetId};
use bsp_i18n::{Kept, kept, text};
use bsp_ipc::storage::message::status::Space;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;
use bsp_store::library::{self, LibraryScan};
use bsp_store::{AppPaths, settings_file};

use super::links::{self, LinkFiles};
use super::memory::rules;
use super::missing::{Look, Looked, Step, Wanted};
use super::place::{Found, Way};
use super::{Answer, Asked, DrawsLayers, fault, signed};
use crate::beside::StaysInUse;
use crate::copies::clip::Site;
use crate::copies::control::Moves;
use crate::copies::hands::FilmStrip;
use crate::copies::mailbox::Post;
use crate::copies::run::Ground;
use crate::copies::{Desk, Network, Shown, Sweep};
use crate::export::Exporter;
use crate::uploads::overview::{Left, Run, State};

mod sharing;

/// How long the copies rest after the place had no room (our own).
const AGAIN: TimeSpan = TimeSpan::from_secs(3600);

/// What the keeper and the desk's own threads post to the control thread.
pub(super) enum Mail {
    Declared(Box<said::Storage>),
    SecretsChanged,
    Ask(StorageOp, Asked),
    /// The test of the place with this id ended.
    Tested {
        place: TargetId,
        found: Result<Found, Kept>,
    },
    /// The files of a link are there, or what was made of them is due.
    LinksChanged,
    /// The look at the place with this id goes on.
    Looked {
        place: TargetId,
        step: Step,
    },
}

/// The looks for clips that are missing here (module doc).
#[derive(Default)]
struct Looks {
    /// The next one waits for the place, or for the end of the one that runs.
    due: Option<Wanted>,
    running: Option<Arc<StopSignal>>,
    bringing: Option<Bringing>,
    /// What the last one that was asked for came to.
    brought: Option<Brought>,
    missing: usize,
    /// Who asked for the clips.
    waiting: Vec<Answer>,
}

/// The public links (module doc).
struct Links {
    files: Arc<LinkFiles>,
    exporter: Arc<dyn Exporter>,
    film_strip: FilmStrip,
    layers: DrawsLayers,
    /// What stops those that are being made.
    making: Vec<Weak<StopSignal>>,
    site: Option<Arc<Site>>,
}

/// Where the test of the place stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Test {
    Idle,
    /// It starts in the next round without a copy on its way.
    Due,
    Running,
}

/// The place (module doc).
pub(super) struct PlaceDesk {
    way: Way,
    post: Post<Mail>,
    clock: Arc<dyn Clock>,
    test: Test,
    /// What the last test since the start came to.
    tested: Option<Result<Found, Kept>>,
    /// Who waits for the test.
    waiting: Vec<Answer>,
    /// When the copies are tried again after the place had no room.
    again: Option<Timestamp>,
    limits: NetworkLimits,
    is_networked: bool,
    /// How it goes, for the host.
    state: Arc<Mutex<StorageState>>,
    is_started: bool,
    looks: Looks,
    links: Links,
}

impl PlaceDesk {
    pub(super) fn new(
        ground: &super::Ground,
        way: Way,
        own: &Ground<Mail>,
        state: Arc<Mutex<StorageState>>,
    ) -> Self {
        let standing = way.standing();
        let is_untested = standing.memory.check().is_none();
        let (limits, is_networked) = (standing.limits(), standing.said.line.is_some());
        let looks = Looks { due: by_itself(&standing.said), ..Looks::default() };
        links::clear_left_folders(&own.paths, &way.id);
        let links = Links {
            files: Arc::new(LinkFiles::load(&own.paths, &way.id, &standing.said.keeps)),
            exporter: Arc::clone(&ground.exporter),
            film_strip: ground.film_strip,
            layers: Arc::clone(&ground.layers),
            making: Vec::new(),
            site: None,
        };
        drop(standing);
        Self {
            way,
            post: own.post.clone(),
            clock: Arc::clone(&own.clock),
            test: if is_untested { Test::Due } else { Test::Idle },
            tested: None,
            waiting: Vec::new(),
            again: None,
            limits,
            is_networked,
            state,
            is_started: false,
            looks,
            links,
        }
    }

    /// Starts the look that is due, once the place is open.
    fn look(&mut self, moves: &Moves<Mail>) {
        if self.looks.running.is_some() || self.closed().is_some() {
            return;
        }
        let Some(wanted) = self.looks.due.take() else { return };
        let (place, label) = (self.target_id(), self.way.standing().said.name.clone());
        let reach = match self.way.reach() {
            Ok(reach) => reach,
            Err(why) => return self.has_looked((0, Some(&why))),
        };
        let stop = Arc::new(StopSignal::new());
        let hung = reach.clone();
        stop.on_stop(move || hung.target().hang_up());
        self.looks.running = Some(Arc::clone(&stop));
        self.looks.bringing = (wanted == Wanted::Everything).then(Bringing::default);
        let look = Look {
            paths: moves.paths().clone(),
            addon: self.way.id.clone(),
            place: place.clone(),
            label,
            reach,
            known: Arc::clone(&self.way.known),
            wanted,
            now: moves.wall(),
            stop,
        };
        let post = self.post.clone();
        let told = move |step| post.own(Mail::Looked { place: place.clone(), step });
        let spawned = std::thread::Builder::new()
            .name("storage-look".to_owned())
            .spawn(move || look.run(&told));
        if let Err(error) = spawned {
            self.looks.running = None;
            let why = kept!("storage.not_looked", error = error.to_string());
            self.has_looked((0, Some(&why)));
        }
    }

    /// Whoever asked for the clips hears what came of it.
    fn has_looked(&mut self, (added, why): (usize, Option<&Kept>)) {
        self.looks.bringing = None;
        if !self.looks.waiting.is_empty() {
            let because = why.map(Kept::said).unwrap_or_default();
            self.looks.brought = Some(Brought { clips: count(added), because });
        }
        for answer in std::mem::take(&mut self.looks.waiting) {
            answer(match why {
                None => Ok(answer::COUNT.write(&count(added))),
                Some(why) => Err(fault(FaultKind::Failed, why.said())),
            });
        }
    }

    fn on_look(&mut self, place: &TargetId, step: Step, moves: &mut Moves<Mail>) {
        match step {
            Step::Adding { done, total, added } => {
                self.looks.bringing = Some(Bringing { done: count(done), total: count(total) });
                // One clip of the batch: the app reads its whole library again for it.
                if let Some(clip) = added {
                    moves.clip_changed(clip);
                }
            }
            Step::Gone(clips) => {
                tracing::info!("{} clips lie at {} no more.", clips.len(), self.way.id);
                for clip in clips {
                    moves.clip_changed(clip);
                }
                moves.look_again();
            }
            Step::Ended(looked) => {
                self.looks.running = None;
                let Looked { added, missing, why } = looked;
                tracing::info!(
                    "{added} clips of {} came back, {missing} are not here.",
                    self.way.id
                );
                if let Some(why) = &why {
                    tracing::warn!("Not every clip was looked at: {}", why.source());
                }
                if self.target_id() == *place {
                    self.looks.missing = missing;
                }
                if self.looks.due != Some(Wanted::Everything) {
                    self.has_looked((added, why.as_ref()));
                }
                if added > 0 {
                    // They count in the page's figures.
                    moves.show_figures();
                }
                moves.look_again();
            }
        }
    }

    /// The add-on says something new.
    fn declared(&mut self, storage: said::Storage, moves: &mut Moves<Mail>) {
        let mut standing = self.way.standing();
        let space = standing.said.space;
        let kept = std::mem::take(&mut standing.said.keeps);
        let let_go: Vec<String> =
            kept.into_iter().filter(|object| !storage.keeps.contains(object)).collect();
        self.links.files.give_up(&let_go);
        let is_moved = standing.declare(storage);
        let has_other_space = standing.said.space != space;
        self.limits = standing.limits();
        let is_untested = standing.memory.check().is_none();
        drop(standing);
        self.way.look_for_secrets();
        if is_moved {
            // What is on its way goes to the place the user left.
            moves.stop_running();
            moves.sweep_again();
            moves.go_on();
            self.tested = None;
            if let Some(look) = &self.looks.running {
                look.stop();
            }
            (self.looks.missing, self.looks.brought) = (0, None);
            self.looks.due = by_itself(&self.way.standing().said);
        }
        if is_moved || (is_untested && self.tested.is_none() && self.test == Test::Idle) {
            self.test = Test::Due;
        }
        if has_other_space && self.again.take().is_some() {
            moves.go_on();
        }
        moves.look_again();
        moves.show_figures();
    }

    fn ask(&mut self, op: StorageOp, asker: Asked, moves: &mut Moves<Mail>) {
        let is_signed = matches!(self.way.standing().said.target, Said::Signed(_));
        if let StorageOp::Publish { clip, quality } = op {
            return match self.closed() {
                _ if !is_signed => (asker.answer)(Err(no_links())),
                Some(reason) => {
                    let why = self.waits_text(reason).said();
                    (asker.answer)(Err(fault(FaultKind::Failed, why)));
                }
                None => self.publish(ClipId::from_u128(clip.0), quality, asker),
            };
        }
        let answer = asker.answer;
        let refused = |why: Kept| Err(fault(FaultKind::Failed, why.said()));
        let result = match op {
            StorageOp::Check => {
                if let Some(why) = self.closed().filter(|why| *why != WaitReason::NotTested) {
                    refused(self.waits_text(why))
                } else {
                    self.test = Test::Due;
                    self.waiting.push(answer);
                    return;
                }
            }
            StorageOp::Show => {
                moves.show_figures();
                let own = by_itself(&self.way.standing().said);
                self.looks.due = self.looks.due.max(own);
                Ok(Blob::default())
            }
            StorageOp::Pause(is_paused) => {
                self.way.standing().pause(is_paused);
                moves.set_paused(is_paused);
                Ok(Blob::default())
            }
            StorageOp::TryAgain => {
                self.again = None;
                moves.go_on();
                moves.try_again();
                if self.way.standing().memory.check().is_none() {
                    self.test = Test::Due;
                }
                Ok(Blob::default())
            }
            StorageOp::Measure if self.is_networked => {
                moves.test_speed();
                Ok(Blob::default())
            }
            StorageOp::Measure => refused(text!("storage.no_line").into()),
            StorageOp::BringBack if matches!(self.way.standing().said.target, Said::Folder(_)) => {
                refused(text!("storage.folder.no_list").into())
            }
            StorageOp::BringBack => {
                if let Some(reason) = self.closed() {
                    refused(self.waits_text(reason))
                } else {
                    self.looks.due = Some(Wanted::Everything);
                    self.looks.brought = None;
                    self.looks.waiting.push(answer);
                    return;
                }
            }
            StorageOp::OnlyThere => Ok(answer::COUNT.write(&count(moves.count_only_copies()))),
            StorageOp::ClipsOf(objects) => return self.clips_of(objects, answer),
            StorageOp::Discard(objects) => {
                self.links.files.give_up(&objects);
                Ok(Blob::default())
            }
            // Answered above.
            StorageOp::Publish { .. } => Err(no_links()),
            StorageOp::Send(clips) => {
                if let Some(reason) = self.closed() {
                    refused(self.waits_text(reason))
                } else {
                    for clip in clips {
                        moves.ask(ClipId::from_u128(clip.0));
                    }
                    Ok(Blob::default())
                }
            }
        };
        answer(result);
    }

    /// The test of `place` ended.
    fn was_tested(
        &mut self,
        place: &TargetId,
        found: Result<Found, Kept>,
        moves: &mut Moves<Mail>,
    ) {
        if self.way.standing().target_id() != *place {
            // The user picked another place meanwhile; its own test follows.
            self.test = Test::Due;
            return;
        }
        if self.test == Test::Running {
            self.test = Test::Idle;
        }
        match &found {
            Ok(found) => {
                tracing::info!("The storage {} passed its test.", self.way.id);
                self.way.standing().passed(TargetCheck {
                    at: moves.wall(),
                    can_delete: found.can_delete,
                    stores_crc64nvme: found.stores_crc64nvme,
                });
                moves.go_on();
                moves.sweep_again();
                moves.look_again();
            }
            Err(why) => {
                tracing::info!("The storage {} failed its test: {}", self.way.id, why.source());
            }
        }
        for answer in std::mem::take(&mut self.waiting) {
            answer(match &found {
                Ok(_) => Ok(Blob::default()),
                Err(why) => Err(fault(FaultKind::Failed, why.said())),
            });
        }
        self.tested = Some(found);
    }

    /// How it goes, from what the round found.
    fn state(&self, shown: &Shown) -> StorageState {
        let overview = &shown.overview;
        let (doing, because) = doing(&overview.state);
        let check = match &self.tested {
            _ if self.test == Test::Running => Check::Running,
            _ if self.is_due() => Check::Due,
            Some(Err(why)) => Check::Failed(why.said()),
            Some(Ok(found)) => Check::Passed {
                can_delete: found.can_delete,
                free: found.free.map(ByteSize::as_bytes),
            },
            None => match self.way.standing().memory.check() {
                Some(check) => Check::Passed { can_delete: check.can_delete, free: None },
                None => Check::None,
            },
        };
        let measured = self.limits.measured.filter(|_| self.is_networked);
        let found = measured.map(|found| said::Found {
            at: Time(found.at.as_unix_millis()),
            upload: u64::from(found.upload.as_bps()),
        });
        let (failed, details) = (overview.failed.as_ref(), overview.details.as_ref());
        StorageState {
            doing,
            because: because.unwrap_or_default(),
            trouble: overview.trouble.clone().unwrap_or_default(),
            is_paused: shown.is_paused,
            check,
            going: overview.going.iter().filter_map(|clip| clip.parse().ok()).collect(),
            waiting: overview.queued.map(count),
            stored: overview.stored.map(count),
            run: overview.run.as_ref().map(upload),
            details: details.map(|own| said::Details {
                done: count(own.done),
                total: count(own.total),
                part: own.share.fraction(),
            }),
            failed: failed.map(|own| Failed {
                clips: count(own.clips),
                details: count(own.details),
                because: own.why.clone(),
            }),
            tries: overview.tries,
            speed: said::Speed { found, ..shown.speed.clone() },
            missing: count(self.looks.missing),
            bringing: self.looks.bringing,
            brought: self.looks.brought.clone(),
        }
    }
}

fn no_links() -> Fault {
    fault(FaultKind::Failed, "A link plays only from a place that gives out addresses")
}

fn give(answer: &Mutex<Option<Answer>>, result: Result<Blob, Fault>) {
    let answer = answer.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(answer) = answer {
        answer(result);
    }
}

/// The user's library as it lies on the disk now.
fn library_of(paths: &AppPaths) -> LibraryScan {
    let storage = settings_file::load(paths).settings.storage;
    library::scan(&paths.clone().with_storage(&storage))
}

/// What a place is looked at for by itself (module doc).
fn by_itself(said: &said::Storage) -> Option<Wanted> {
    matches!(said.target, Said::Signed(_)).then_some(Wanted::Unknown)
}

fn count(clips: usize) -> u32 {
    u32::try_from(clips).unwrap_or(u32::MAX)
}

/// What the uploads do in the words of the contract, and why.
fn doing(state: &State) -> (Doing, Option<String>) {
    match state {
        State::Looking => (Doing::Looking, None),
        State::UpToDate => (Doing::UpToDate, None),
        State::Partly => (Doing::Partly, None),
        State::Going(held) => (Doing::Uploading, held.clone()),
        State::Details => (Doing::Details, None),
        State::Starting => (Doing::Starting, None),
        State::Testing => (Doing::Testing, None),
        State::NotReady(why) => (Doing::NotReady, Some(why.clone())),
        State::Held(why) => (Doing::Held, Some(why.clone())),
        State::Waiting(why) => (Doing::Waiting, Some(why.clone())),
        State::Paused => (Doing::Paused, None),
        State::Stopped(why) => (Doing::Stopped, Some(why.clone())),
    }
}

fn upload(run: &Run) -> Upload {
    Upload {
        sent: run.sent,
        total: run.total,
        part: run.share.fraction(),
        rate: run.rate.map(|rate| u64::from(rate.as_bps())),
        left: run.left.map(|left| match left {
            Left::UnderAMinute => secs(30),
            Left::Minutes(minutes) => mins(i64::from(minutes)),
            Left::Hours(hours) => mins(i64::from(hours) * 60),
        }),
    }
}

impl Drop for PlaceDesk {
    fn drop(&mut self) {
        if let Some(look) = &self.looks.running {
            look.stop();
        }
        self.links.making.iter().filter_map(Weak::upgrade).for_each(|making| making.stop());
    }
}

impl Desk for PlaceDesk {
    type Mail = Mail;

    fn sweep(&self) -> Sweep {
        match self.way.standing().said.target {
            Said::Signed(_) => signed::sweep,
            Said::S3(_) | Said::Folder(_) => sweep_leftovers,
        }
    }

    fn checksum(&self) -> bool {
        self.way.standing().memory.check().is_some_and(|check| check.stores_crc64nvme)
    }

    fn rules(&self) -> CloudSettings {
        rules(&self.way.standing().said.rules)
    }

    fn target_id(&self) -> TargetId {
        self.way.standing().target_id()
    }

    fn label(&self) -> Option<String> {
        let standing = self.way.standing();
        standing.is_set_up().then(|| standing.said.name.clone())
    }

    fn after_upload(&self) -> AfterUpload {
        self.way.standing().after_upload()
    }

    fn closed(&self) -> Option<WaitReason> {
        let standing = self.way.standing();
        match () {
            () if standing.said.closed.is_some() => Some(WaitReason::ModuleOff),
            () if !standing.is_set_up() => Some(WaitReason::NoTarget),
            () if !standing.has_secrets => Some(WaitReason::KeysMissing),
            () => standing.memory.check().is_none().then_some(WaitReason::NotTested),
        }
    }

    fn network(&self) -> Option<Network<'_>> {
        self.is_networked.then(|| Network {
            limits: &self.limits,
            address: self.way.address(),
            connection: bsp_cloud::connection,
        })
    }

    fn measured(&mut self, found: LineMeasurement, _moves: &mut Moves<Mail>) {
        let mut standing = self.way.standing();
        standing.measured(found);
        self.limits = standing.limits();
    }

    fn waits_text(&self, reason: WaitReason) -> Kept {
        let closed = self.way.standing().said.closed.clone();
        if let Some(words) = closed.filter(|_| reason == WaitReason::ModuleOff) {
            return words.into();
        }
        match (reason, &self.tested) {
            (WaitReason::NotTested, Some(Err(why))) => why.clone(),
            (WaitReason::NotTested, _) => text!("storage.testing").into(),
            (WaitReason::NoTarget, _) => text!("storage.no_place").into(),
            (WaitReason::KeysMissing, _) => text!("storage.no_secret").into(),
            (WaitReason::NoRecorder, _) => text!("storage.no_recorder").into(),
            (other, _) => other.message().into(),
        }
    }

    fn badge(&self, reason: WaitReason) -> String {
        let standing = self.way.standing();
        let own = Some(&standing.said.waits).filter(|own| !own.is_empty());
        let own = own.filter(|_| reason == WaitReason::ModuleOff);
        own.map_or_else(|| reason.badge().to_owned(), Clone::clone)
    }

    fn target(&self) -> Result<Arc<dyn Target>, Kept> {
        self.way.target()
    }

    fn begin(&mut self, site: &Arc<Site>) {
        self.links.site = Some(Arc::clone(site));
    }

    /// A clip that gets another picture leaves the one a link shows.
    fn stays_in_use(&self) -> Arc<StaysInUse> {
        let keeps = self.way.standing().said.keeps.clone();
        Arc::new(move |object| keeps.iter().any(|own| own == object))
    }

    fn on(&mut self, mail: Mail, moves: &mut Moves<Mail>) {
        match mail {
            Mail::Declared(storage) => self.declared(*storage, moves),
            Mail::SecretsChanged => {
                self.way.look_for_secrets();
                self.test = Test::Due;
                moves.go_on();
            }
            Mail::Ask(op, asker) => self.ask(op, asker, moves),
            // The round looks at them.
            Mail::LinksChanged => {}
            Mail::Tested { place, found } => self.was_tested(&place, found, moves),
            Mail::Looked { place, step } => self.on_look(&place, step, moves),
        }
    }

    fn round(&mut self, moves: &mut Moves<Mail>) {
        if !std::mem::replace(&mut self.is_started, true) {
            moves.set_paused(self.way.standing().memory.is_paused());
            moves.show_figures();
        }
        if self.again.is_some_and(|again| self.clock.now() >= again) {
            self.again = None;
            moves.go_on();
        }
        self.look(moves);
        self.clear_links();
    }

    fn is_due(&self) -> bool {
        let standing = self.way.standing();
        self.test == Test::Due
            && standing.is_set_up()
            && standing.has_secrets
            && standing.said.closed.is_none()
    }

    fn is_busy(&self) -> bool {
        self.test == Test::Running
    }

    fn start_due(&mut self, _moves: &mut Moves<Mail>) {
        self.test = Test::Running;
        let (way, post, place) = (self.way.clone(), self.post.clone(), self.target_id());
        let spawned =
            std::thread::Builder::new().name("storage-test".to_owned()).spawn(move || {
                post.own(Mail::Tested { place, found: way.test() });
            });
        if let Err(error) = spawned {
            tracing::error!("The test of a storage did not start: {error}");
            self.test = Test::Idle;
        }
    }

    fn next_look(&self) -> Option<TimeSpan> {
        let again = self.again?;
        Some(again.since(self.clock.now()).max(TimeSpan::from_secs(1)))
    }

    fn copy_ended(&mut self, moves: &mut Moves<Mail>) {
        if self.way.had_no_room() && moves.is_halted() {
            self.again = Some(self.clock.now() + AGAIN);
        }
    }

    fn space(&self) -> Option<Space> {
        let space = self.way.standing().said.space?;
        Some(Space { used: space.used, limit: space.limit, full: self.again.is_some() })
    }

    fn can_delete(&self) -> Option<bool> {
        self.way.standing().memory.check().map(|check| check.can_delete)
    }

    fn show(&mut self, shown: Shown) -> bool {
        let new = self.state(&shown);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let is_new = *state != new;
        *state = new;
        is_new
    }
}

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
//!   the account is another; one that broke off is made again after [`LOOK_AGAIN`]. One look runs
//!   at a time, on a thread of its own.
//! - **Copies whose clip is gone** are looked for when the add-on asks and when a clip was not there
//!   to be read, also while the storage is closed.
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
use super::place::{Found, Way, words_of};
use super::{Answer, Asked, DrawsLayers, fault, signed};
use crate::beside::StaysInUse;
use crate::copies::clip::Site;
use crate::copies::control::Moves;
use crate::copies::hands::FilmStrip;
use crate::copies::mailbox::Post;
use crate::copies::run::Ground;
use crate::copies::{Desk, Kind, Network, Shown, Sweep, Words};
use crate::export::Exporter;
use crate::uploads::overview::{Left, Run, State};

mod sharing;

/// How long the copies rest after the place had no room (our own).
const AGAIN: TimeSpan = TimeSpan::from_secs(3600);

/// How long after a look at a signed place broke off the next one is made by itself (our own).
const LOOK_AGAIN: TimeSpan = TimeSpan::from_secs(900);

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
    /// A file was not there to be read.
    Gone,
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
    /// It waits until then: the one before it broke off.
    not_before: Option<Timestamp>,
    running: Option<(Wanted, Arc<StopSignal>)>,
    bringing: Option<Bringing>,
    /// How many clips the last one that was asked for brought.
    brought: Option<u32>,
    /// Why the last one, asked for or not, did not look at every clip.
    because: String,
    missing: usize,
    /// Who asked for the clips.
    waiting: Vec<Answer>,
    /// The copies whose clip is gone are to be looked for, and who asked for it.
    is_recheck_due: bool,
    rechecks: Vec<Answer>,
}

/// The public links (module doc).
struct Links {
    files: Arc<LinkFiles>,
    exporter: Arc<dyn Exporter>,
    film_strip: FilmStrip,
    layers: DrawsLayers,
    /// What stops those that are being made.
    making: Vec<Weak<StopSignal>>,
    threads: super::Threads,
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
    connection: super::AsksConnection,
    words: Words,
    /// How it goes, for the host.
    state: Arc<Mutex<StorageState>>,
    is_started: bool,
    /// The host heard how it goes: from the first word on the app reaches the storage.
    is_shown: bool,
    looks: Looks,
    links: Links,
}

impl PlaceDesk {
    pub(super) fn new(
        ground: &super::Ground,
        way: Way,
        own: &Ground<Mail>,
        (state, threads): (Arc<Mutex<StorageState>>, super::Threads),
    ) -> Self {
        let standing = way.standing();
        let is_untested = standing.is_untested();
        let (limits, is_networked) = (standing.limits(), standing.said.line.is_some());
        let looks = Looks { due: by_itself(&standing.said), ..Looks::default() };
        links::clear_left_folders(&own.paths, &way.id);
        let links = Links {
            files: Arc::new(LinkFiles::load(&own.paths, &way.id, &standing.said.keeps)),
            exporter: Arc::clone(&ground.exporter),
            film_strip: ground.film_strip,
            layers: Arc::clone(&ground.layers),
            making: Vec::new(),
            threads,
            site: None,
        };
        let words = words_of(&standing.said);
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
            connection: ground.connection,
            words,
            state,
            is_started: false,
            is_shown: false,
            looks,
            links,
        }
    }

    /// Starts the look that is due, once the place is open.
    fn look(&mut self, moves: &Moves<Mail>) {
        let Some(wanted) = self.next_wanted() else { return };
        // Every look looks for those.
        self.looks.is_recheck_due = false;
        let (place, label) = (self.target_id(), self.way.standing().said.name.clone());
        let reach = match self.way.reach() {
            Ok(reach) => reach,
            Err(why) => return self.has_looked(wanted, (0, Some(&why))),
        };
        let stop = Arc::new(StopSignal::new());
        let hung = reach.clone();
        stop.on_stop(move || hung.target().hang_up());
        self.looks.running = Some((wanted, Arc::clone(&stop)));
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
            self.has_looked(wanted, (0, Some(&why)));
        }
    }

    /// What the look that begins now is for.
    fn next_wanted(&mut self) -> Option<Wanted> {
        if self.looks.running.is_some() {
            return None;
        }
        let is_early = self.looks.not_before.is_some_and(|until| self.clock.now() < until);
        if !is_early && self.closed().is_none() {
            self.looks.not_before = None;
            if let Some(wanted) = self.looks.due.take() {
                return Some(wanted);
            }
        }
        self.looks.is_recheck_due.then_some(Wanted::Gone)
    }

    /// Whoever asked for the clips hears what came of it.
    fn has_looked(&mut self, wanted: Wanted, (added, why): (usize, Option<&Kept>)) {
        if !self.looks.is_recheck_due {
            for answer in std::mem::take(&mut self.looks.rechecks) {
                answer(why.map_or_else(
                    || Ok(Blob::default()),
                    |why| Err(fault(FaultKind::Failed, why.said())),
                ));
            }
        }
        if wanted == Wanted::Gone || self.looks.due == Some(Wanted::Everything) {
            return;
        }
        self.looks.bringing = None;
        self.looks.because = why.map(Kept::said).unwrap_or_default();
        if !self.looks.waiting.is_empty() {
            self.looks.brought = Some(count(added));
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
                let Some((wanted, _)) = self.looks.running.take() else { return };
                let Looked { added, missing, why } = looked;
                tracing::info!(
                    "{added} clips of {} came back, {missing} are not here.",
                    self.way.id
                );
                if let Some(why) = &why {
                    tracing::warn!("Not every clip was looked at: {}", why.source());
                }
                self.has_looked(wanted, (added, why.as_ref()));
                if wanted == Wanted::Gone {
                    return;
                }
                if self.target_id() == *place {
                    self.looks.missing = missing;
                }
                if why.is_some() && self.looks.due.is_none() && self.target_id() == *place {
                    let is_again = by_itself(&self.way.standing().said).is_some();
                    self.looks.due = is_again.then_some(wanted);
                    self.looks.not_before = Some(self.clock.now() + LOOK_AGAIN);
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
        let (space, rules) = (standing.said.space, standing.said.rules.clone());
        let kept = std::mem::take(&mut standing.said.keeps);
        let let_go: Vec<String> =
            kept.into_iter().filter(|object| !storage.keeps.contains(object)).collect();
        self.links.files.give_up(&let_go);
        let is_moved = standing.declare(storage);
        let room = |space: Option<said::Space>| space.map(|own| own.limit.saturating_sub(own.used));
        // Less of it is what the clips on their way take.
        let has_more_room = room(standing.said.space) > room(space);
        let has_other_rules = standing.said.rules != rules;
        self.limits = standing.limits();
        let is_untested = standing.is_untested();
        drop(standing);
        self.way.look_for_secrets();
        if is_moved {
            // What is on its way goes to the place the user left.
            moves.stop_running();
            moves.sweep_again();
            moves.go_on();
            self.tested = None;
            if let Some((_, look)) = &self.looks.running {
                look.stop();
            }
            (self.looks.missing, self.looks.brought) = (0, None);
            (self.looks.because, self.looks.not_before) = (String::new(), None);
            self.looks.due = by_itself(&self.way.standing().said);
        }
        if is_moved || (is_untested && self.tested.is_none() && self.test == Test::Idle) {
            self.test = Test::Due;
        }
        if has_more_room && self.again.take().is_some() {
            moves.go_on();
        }
        if is_moved || has_other_rules {
            // Which clips go is another question now, and the page shows its figures.
            moves.look_again();
            moves.show_figures();
        }
    }

    fn ask(&mut self, op: StorageOp, asker: Asked, moves: &mut Moves<Mail>) {
        let is_signed = matches!(self.way.standing().said.target, Said::Signed(_));
        if let StorageOp::Publish { clip, quality } = op {
            return match self.closed() {
                _ if !is_signed => (asker.answer)(Err(no_links())),
                Some(reason) => (asker.answer)(refused(self.waits_text(reason))),
                None => self.publish(ClipId::from_u128(clip.0), quality, asker),
            };
        }
        let answer = asker.answer;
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
                self.looks.not_before = None;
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
                if self.way.standing().is_untested() {
                    self.test = Test::Due;
                }
                Ok(Blob::default())
            }
            StorageOp::Measure if self.is_networked => {
                moves.test_speed();
                Ok(Blob::default())
            }
            StorageOp::Measure => refused(text!("storage.no_line")),
            StorageOp::BringBack if matches!(self.way.standing().said.target, Said::Folder(_)) => {
                refused(text!("storage.folder.no_list"))
            }
            StorageOp::BringBack => return self.bring_back(answer),
            StorageOp::Recheck if !is_signed => refused(text!("storage.folder.no_list")),
            StorageOp::Recheck => return self.recheck(answer),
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

    /// Brings what this library is missing, once the place was looked through.
    fn bring_back(&mut self, answer: Answer) {
        if let Some(reason) = self.closed() {
            return answer(refused(self.waits_text(reason)));
        }
        self.looks.due = Some(Wanted::Everything);
        (self.looks.brought, self.looks.not_before) = (None, None);
        self.looks.waiting.push(answer);
    }

    /// Compares the copies with what lies there, as soon as nothing else looks.
    fn recheck(&mut self, answer: Answer) {
        if let Some(why) = self.way.standing().why_not() {
            return answer(refused(why));
        }
        self.looks.is_recheck_due = true;
        self.looks.rechecks.push(answer);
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
            has_passed: self.way.standing().memory.check().is_some(),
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
            brought: self.brought(),
        }
    }

    /// What the looks came to, once there is anything to say of them.
    fn brought(&self) -> Option<Brought> {
        let because = self.looks.because.clone();
        let is_said = self.looks.brought.is_some() || !because.is_empty();
        is_said.then(|| Brought { clips: self.looks.brought.unwrap_or_default(), because })
    }
}

fn refused(why: impl Into<Kept>) -> Result<Blob, Fault> {
    let why: Kept = why.into();
    Err(fault(FaultKind::Failed, why.said()))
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
        if let Some((_, look)) = &self.looks.running {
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
        self.way.standing().missing()
    }

    fn network(&self) -> Option<Network<'_>> {
        self.is_networked.then(|| Network {
            limits: &self.limits,
            address: self.way.address(),
            connection: self.connection,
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
            _ if self.words.kind() != Kind::Service => self.words.waits(reason),
            (WaitReason::NotTested, Some(Err(why))) => why.clone(),
            (WaitReason::NotTested, _) => text!("storage.testing").into(),
            (WaitReason::NoTarget, _) => text!("storage.no_place").into(),
            (WaitReason::KeysMissing, _) => text!("storage.no_secret").into(),
            _ => self.words.waits(reason),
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

    /// A clip that gets another picture leaves the one a link shows, which exists for that link alone
    /// from then on.
    fn stays_in_use(&self) -> Arc<StaysInUse> {
        let keeps = self.way.standing().said.keeps.clone();
        let (files, place) = (Arc::clone(&self.links.files), self.target_id());
        Arc::new(move |object| {
            let is_kept = keeps.iter().any(|own| own == object);
            if is_kept {
                files.made(&place, object);
            }
            is_kept
        })
    }

    fn on(&mut self, mail: Mail, moves: &mut Moves<Mail>) {
        match mail {
            Mail::Declared(storage) => self.declared(*storage, moves),
            Mail::SecretsChanged => {
                let had_secrets = self.way.standing().has_secrets;
                self.way.look_for_secrets();
                let standing = self.way.standing();
                // One given in the place of another is proven anew.
                if standing.is_untested() || had_secrets && !standing.is_signed() {
                    self.test = Test::Due;
                }
                drop(standing);
                moves.go_on();
            }
            Mail::Ask(op, asker) => self.ask(op, asker, moves),
            Mail::Gone => self.looks.is_recheck_due = true,
            // The round looks at them.
            Mail::LinksChanged => {}
            Mail::Tested { place, found } => self.was_tested(&place, found, moves),
            Mail::Looked { place, step } => self.on_look(&place, step, moves),
        }
    }

    fn round(&mut self, moves: &mut Moves<Mail>) {
        if !std::mem::replace(&mut self.is_started, true) {
            moves.set_paused(self.way.standing().memory.is_paused());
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
        let look = self.looks.not_before.filter(|_| self.looks.due.is_some());
        let again = self.again.into_iter().chain(look).min()?;
        Some(again.since(self.clock.now()).max(TimeSpan::from_secs(1)))
    }

    fn copy_ended(&mut self, moves: &mut Moves<Mail>) {
        if self.way.had_no_room() && moves.is_halted() {
            self.again = Some(self.clock.now() + AGAIN);
        }
    }

    fn space(&self) -> Option<Space> {
        let space = self.way.standing().said.space?;
        Some(Space {
            used: space.used,
            limit: space.limit,
            full: self.again.is_some() && !space.is_held,
        })
    }

    fn can_delete(&self) -> Option<bool> {
        self.way.standing().can_delete()
    }

    fn show(&mut self, shown: Shown) -> bool {
        let new = self.state(&shown);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let is_new = !std::mem::replace(&mut self.is_shown, true) || *state != new;
        *state = new;
        is_new
    }
}

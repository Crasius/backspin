//! Backspin Cloud on the control thread (`bsp_addon_kit::copies::Desk`): the account, the space,
//! the gates and what the user asked for on the page.
//!
//! - **The gates**, in order: signed in, the account read, a plan running; then this PC's
//!   connection (none, or metered).
//! - **The account is read** (`GET` of the account and the space, on `cloud-account`) when the page
//!   opens, after an upload ended, after the user deleted a clip there or made or ended a link,
//!   when a clip's menu opens and the last read is older than [`MENU`] (what the menu offers
//!   follows the plan, and the next menu shows it), and every [`ROUND`]. The links are read with
//!   it (`crate::share`). Also when the add-on starts, when the user signed in and when the pointer
//!   comes back to the page after a trip to the account page. A read never waits, neither for a
//!   game nor for the recorder: only the uploads the add-on starts by itself do. What asks for one
//!   while another is on its way gets one of its own after it.
//! - **The last read is kept** (`crate::seen`) and holds from the add-on's start until the next
//!   one: the page shows the plan at once and a clip can be shared, before any answer. The
//!   service still answers for each upload and link by the plan as it is.
//! - **A sign-in** (`crate::service::sign_in`) ends with the browser's redirect, or after
//!   [`TRIP`] without one. One asked for while a sign-out still speaks to the service starts after
//!   it: both use the one line of the tokens, and the end of the sign-out closes the line and
//!   deletes the tokens held.
//! - **No room.** An upload that did not fit stops the uploads. They go on when a read of the space
//!   shows room for that clip, and are tried once more every [`AGAIN`].
//! - **Clips this PC does not know** (`crate::restore`) are looked for after the first read of the
//!   account since the add-on started or the user signed in, when the page opens and when the user
//!   asks for them there. A look that broke off goes on after the next read. None waits for a game
//!   or for the uploads.
//! - **Copies whose clip is gone** (`crate::purge`) are looked for when a clip was not there, and
//!   when a plan ended and its clips were due to be deleted.

use std::cell::Cell;
use std::sync::{Arc, Mutex, PoisonError};

use bsp_addon::message::status::Space;
use bsp_addon::message::{Links, Status};
use bsp_addon_kit::copies::Desk;
use bsp_addon_kit::copies::control::Moves;
use bsp_addon_kit::copies::mailbox::Post;
use bsp_cloud::gate::WaitReason;
use bsp_cloud::settings::AfterUpload;
use bsp_cloud::target::Target;
use bsp_cloud::{CloudSettings, TargetId};
use bsp_i18n::{Kept, Text, kept, t, text};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, Timestamp, WallTime, utc_offset_minutes};
use bsp_store::AppPaths;
use ui_widgets::time_text;

use crate::addon::LABEL;
use crate::place::Standing;
use crate::purge;
use crate::restore::{Look, Looks, Step, Wanted};
use crate::run::World;
use crate::seen::{self, Seen};
use crate::service::answers::{Account, PlanStatus, Storage};
use crate::service::sign_in::{self, Attempt, Outcome};
use crate::service::{Api, News, NoRoom, Refused, Why};
use crate::settings::{self, CloudStorageSettings, account_id};
use crate::share::Shares;
use crate::target::{CloudTarget, Ways, sweep};
use crate::ui::{Ask, Model, Room, Stand};

/// The add-on's normal round of the account (our own).
const ROUND: TimeSpan = TimeSpan::from_secs(900);
/// How old the account may be when a menu asks (our own).
const MENU: TimeSpan = TimeSpan::from_secs(60);
/// The shortest wait after a read that failed (our own).
const SOONEST: TimeSpan = TimeSpan::from_secs(60);
/// How long a sign-in waits for the browser (our own: time to sign up and find the mail).
const TRIP: TimeSpan = TimeSpan::from_secs(1800);
/// How long the uploads rest after one did not fit (our own).
const AGAIN: TimeSpan = TimeSpan::from_secs(3600);
/// How long Windows' word on the connection is taken for true (our own; one call takes 5 ms).
const LINE_HOLDS: TimeSpan = TimeSpan::from_secs(5);

/// What this add-on posts to its control thread.
pub(crate) enum Mail {
    /// The user asked for something on the page, or came to it.
    View(Ask),
    News(News),
    /// The browser's part of the sign-in ended.
    SignIn(Outcome),
    /// A read of the account ended.
    Read(Result<(Account, Storage), Refused>),
    /// The look for copies whose clip is gone ended.
    Purged(Result<Vec<ClipId>, String>),
    /// A look for clips this PC does not know goes on, or ended.
    Look(Step),
    /// Both tokens are gone.
    SignedOut,
    /// The browser did not open.
    NoBrowser(std::io::Error),
}

/// What the desk is made of (`crate::run`).
pub(crate) struct Office {
    pub(crate) paths: AppPaths,
    pub(crate) ways: Ways,
    pub(crate) world: World,
    pub(crate) post: Post<Mail>,
    /// What the threads that serve the app know.
    pub(crate) standing: Arc<Mutex<Standing>>,
    pub(crate) shares: Arc<Shares>,
    /// What the page shows.
    pub(crate) page: Arc<Mutex<Model>>,
}

/// An upload that did not fit (module doc, No room).
struct Shortage {
    room: NoRoom,
    until: Timestamp,
    /// The uploads were let go on to try again.
    is_tried: bool,
}

/// A sign-out that still speaks to the service, and what follows it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SigningOut {
    Rest,
    /// The user asked to sign in again meanwhile (module doc).
    SignIn,
}

/// The look for copies whose clip is gone, made while the clips were due to go at this time.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Purged {
    deletion_at: Option<WallTime>,
}

/// Backspin Cloud on the control thread (module doc).
pub(crate) struct CloudDesk {
    office: Office,
    settings: CloudStorageSettings,
    /// The account and its space, once read; gone with the sign-in.
    account: Option<Account>,
    storage: Storage,
    /// The add-on reads the account from then on.
    next_read: Timestamp,
    /// When the last read that came back well was asked for.
    read_at: Option<Timestamp>,
    /// The read on its way, since when.
    reading: Option<Timestamp>,
    /// Why the last read failed.
    trouble: Option<Kept>,
    /// The sign-in in the browser, and when it is given up.
    attempt: Option<(Attempt, Timestamp)>,
    /// What the last sign-in or sign-out came to, when it is worth a word.
    note: Option<Kept>,
    /// The user went to the account page and may come back with another plan.
    is_away: bool,
    shortage: Option<Shortage>,
    /// The look for copies whose clip is gone waits, or runs.
    is_purge_due: bool,
    is_purging: bool,
    /// The last such look (module doc).
    purged: Option<Purged>,
    /// The looks for clips this PC does not know (module doc).
    looks: Looks,
    /// The clips only in the cloud, while the page asks whether to sign out.
    leaving: Option<usize>,
    signing_out: Option<SigningOut>,
    line: Cell<Option<(Timestamp, Option<WaitReason>)>>,
}

impl CloudDesk {
    pub(crate) fn new(office: Office) -> Self {
        let loaded = settings::load(&office.paths);
        if let Some(note) = &loaded.note {
            tracing::warn!("The add-on's settings: {note:?}");
        }
        let next_read = office.ways.clock.now();
        let settings = loaded.settings;
        let mut seen = None;
        if office.ways.tokens.is_signed_in() {
            seen = seen::load(&office.paths, settings.account.as_ref());
        } else {
            seen::forget(&office.paths);
        }
        let (account, storage) = seen.map(|seen| (seen.account, seen.storage)).unzip();
        Self {
            office,
            settings,
            account,
            storage: storage.unwrap_or_default(),
            next_read,
            read_at: None,
            reading: None,
            trouble: None,
            attempt: None,
            note: None,
            is_away: false,
            shortage: None,
            is_purge_due: false,
            is_purging: false,
            purged: None,
            looks: Looks { due: Some(Wanted::Unknown), ..Looks::default() },
            leaving: None,
            signing_out: None,
            line: Cell::new(None),
        }
    }

    fn now(&self) -> Timestamp {
        self.office.ways.clock.now()
    }

    fn is_signed_in(&self) -> bool {
        self.office.ways.tokens.is_signed_in() && self.signing_out.is_none()
    }

    fn has_running_plan(&self) -> bool {
        self.account.as_ref().is_some_and(Account::has_running_plan)
    }

    /// What the user asked for on the page.
    fn on_ask(&mut self, ask: Ask, moves: &mut Moves<Mail>) {
        match ask {
            Ask::Opened => {
                self.want(Wanted::Unknown);
                self.next_read = self.now();
            }
            Ask::Back => {
                if self.is_away {
                    self.next_read = self.now();
                }
            }
            Ask::Start => self.sign_in(),
            Ask::OpenAgain => {
                if let Some((attempt, until)) = &mut self.attempt {
                    *until = self.office.ways.clock.now() + TRIP;
                    let address = attempt.address().to_owned();
                    self.browse(address);
                }
            }
            Ask::AccountPage => {
                let page = self.account.as_ref().map(|account| account.page.clone());
                if let Some(page) = page.filter(|page| self.office.world.hosts.may_open(page)) {
                    self.is_away = true;
                    self.browse(page);
                }
            }
            Ask::Rules(rules) => {
                let account = self.settings.account.take();
                self.settings = CloudStorageSettings { account, ..*rules };
                self.save(moves);
            }
            Ask::AddClips => {
                self.looks.due = Some(Wanted::Everything);
                self.next_read = self.now();
            }
            Ask::Pause(paused) => moves.set_paused(paused),
            Ask::SignOut => match moves.count_only_copies() {
                0 => self.sign_out(moves),
                only => self.leaving = Some(only),
            },
            Ask::SignOutNow => self.sign_out(moves),
            Ask::Stay => self.leaving = None,
        }
    }

    /// Saves the settings; a failure is the page's to say. The library is planned anew.
    fn save(&self, moves: &mut Moves<Mail>) {
        moves.look_again();
        if let Err(error) = settings::save(&self.office.paths, &self.settings) {
            moves.problem(kept!("note.not_saved", error = error.to_string()));
        }
    }

    fn sign_in(&mut self) {
        if let Some(then) = &mut self.signing_out {
            *then = SigningOut::SignIn;
            return;
        }
        // The one before listens no more.
        self.attempt = None;
        self.note = None;
        let post = self.office.post.clone();
        let started = sign_in::start(&self.office.ways.tokens, move |outcome| {
            post.own(Mail::SignIn(outcome));
        });
        match started {
            Ok(attempt) => {
                self.browse(attempt.address().to_owned());
                self.attempt = Some((attempt, self.now() + TRIP));
            }
            Err(error) => self.note = Some(kept!("note.not_started", error)),
        }
    }

    /// Opens `address` in the browser, on a thread that can wait for the shell.
    fn browse(&self, address: String) {
        let (browser, post) = (Arc::clone(&self.office.world.browser), self.office.post.clone());
        spawn("cloud-browser", move || {
            if let Err(error) = browser(&address) {
                post.own(Mail::NoBrowser(error));
            }
        });
    }

    fn signed_in(&mut self, outcome: Outcome, moves: &mut Moves<Mail>) {
        self.attempt = None;
        match outcome {
            Outcome::SignedIn(account) => {
                // The browser went on to the account page when no plan runs.
                self.is_away = true;
                self.trouble = None;
                if let Some(account) = account {
                    self.take_account(*account, moves);
                } else {
                    // It may be another one: until it is read, no copy counts as this account's.
                    self.settings.account = None;
                    self.save(moves);
                }
                moves.go_on();
                self.want(Wanted::Unknown);
                self.next_read = self.now();
            }
            Outcome::Cancelled => self.note = Some(kept!("note.cancelled")),
            Outcome::Failed(why) => self.note = Some(why),
        }
    }

    /// Everything of the account goes from this PC's view of it; the clips and their copies stay.
    fn signed_out(&mut self, note: Option<Kept>, moves: &mut Moves<Mail>) {
        moves.stop_running();
        seen::forget(&self.office.paths);
        self.account = None;
        self.storage = Storage::default();
        self.trouble = None;
        self.is_away = false;
        self.shortage = None;
        self.leaving = None;
        self.is_purge_due = false;
        self.looks = Looks { is_running: self.looks.is_running, ..Looks::default() };
        self.note = note;
    }

    fn sign_out(&mut self, moves: &mut Moves<Mail>) {
        self.signing_out = Some(SigningOut::Rest);
        self.signed_out(None, moves);
        let (tokens, post) = (Arc::clone(&self.office.ways.tokens), self.office.post.clone());
        spawn("cloud-sign-out", move || {
            tokens.sign_out();
            post.own(Mail::SignedOut);
        });
    }

    /// Reads the account on a thread of its own.
    fn read(&mut self) {
        if self.reading.is_some() || !self.is_signed_in() {
            return;
        }
        let api = Api::new(Arc::clone(&self.office.ways.tokens));
        let now = self.now();
        self.reading = Some(now);
        // What asks for a read from here on may have come too late for this one: it gets another.
        self.next_read = now + ROUND;
        let (post, shares) = (self.office.post.clone(), Arc::clone(&self.office.shares));
        let paths = self.office.paths.clone();
        spawn("cloud-account", move || {
            let read = api.account().and_then(|account| {
                let of = (&account_id(&account.email), account.can_share());
                shares.refresh(&api, &paths, of);
                Ok((account, api.storage()?))
            });
            // Its connections close with it.
            drop(api);
            post.own(Mail::Read(read));
        });
    }

    fn take_account(&mut self, account: Account, moves: &mut Moves<Mail>) {
        let id = account_id(&account.email);
        if self.settings.account.as_ref() != Some(&id) {
            self.settings.account = Some(id);
            self.purged = None;
            self.save(moves);
            moves.sweep_again();
        }
        if self.account.as_ref().is_some_and(|held| held.plan != account.plan) {
            self.is_away = false;
        }
        self.account = Some(account);
    }

    fn was_read(&mut self, read: Result<(Account, Storage), Refused>, moves: &mut Moves<Mail>) {
        let asked_at = self.reading.take();
        if !self.is_signed_in() {
            return;
        }
        let now = self.now();
        let (account, storage) = match read {
            Ok(read) => read,
            // The end of the sign-in comes as news of its own.
            Err(refused) if refused.why == Why::SignedOut => return,
            Err(Refused { error, .. }) => {
                tracing::info!("The account was not read: {error}");
                self.next_read = now + error.retry_after.unwrap_or(SOONEST).max(SOONEST);
                self.trouble = Some(error.what);
                return;
            }
        };
        self.read_at = asked_at;
        self.trouble = None;
        seen::save(&self.office.paths, &Seen { account: account.clone(), storage });
        self.storage = storage;
        self.take_account(account, moves);
        if self.has_running_plan() {
            self.purged = None;
            let room = storage.limit_bytes.unwrap_or(0).saturating_sub(storage.used_bytes);
            if self.shortage.as_ref().is_none_or(|shortage| shortage.room.needs <= room) {
                self.shortage = None;
                moves.go_on();
            }
        } else if self.purged != Some(Purged { deletion_at: storage.deletion_at })
            && storage.deletion_at.is_none_or(|at| at <= moves.wall())
        {
            self.is_purge_due = true;
        }
        if !self.looks.is_running
            && let Some(wanted) = self.looks.due.take()
        {
            self.look(wanted);
        }
    }

    /// A look for `wanted` is due, or the greater one that is already.
    fn want(&mut self, wanted: Wanted) {
        self.looks.due = self.looks.due.max(Some(wanted));
    }

    /// Looks for clips this PC does not know, on a thread of its own.
    fn look(&mut self, wanted: Wanted) {
        let Some(account) = self.settings.account.clone() else { return };
        self.looks.is_running = true;
        let target = CloudTarget::new(self.office.ways.clone());
        let known = Arc::clone(&self.office.ways.known);
        let (paths, post) = (self.office.paths.clone(), self.office.post.clone());
        spawn("cloud-look", move || {
            let look =
                Look { paths: &paths, account: &account, target: &target, known: &known, wanted };
            look.run(&|step| post.own(Mail::Look(step)));
        });
    }

    fn on_look(&mut self, step: Step, moves: &mut Moves<Mail>) {
        match step {
            Step::Adding { done, total, added } => {
                self.looks.adding = Some((done, total));
                // One clip of the batch: the app reads its whole library again for it.
                if let Some(clip) = added {
                    moves.clip_changed(clip);
                }
            }
            Step::Ended(looked) => {
                self.looks.is_running = false;
                self.looks.adding = None;
                tracing::info!(
                    "{} clips of Backspin Cloud were added to the library, {} are not in it.",
                    looked.added,
                    looked.missing
                );
                if let Some(why) = &looked.why {
                    tracing::warn!("Not every clip was looked at: {}", why.source());
                    self.want(Wanted::Unknown);
                }
                if self.is_signed_in() {
                    self.looks.looked = looked;
                }
                moves.look_again();
            }
        }
    }

    /// Looks for copies whose clip is gone, on a thread of its own.
    fn purge(&mut self) {
        self.is_purge_due = false;
        let Some(account) = self.settings.account.clone() else { return };
        let target = CloudTarget::new(self.office.ways.clone());
        self.is_purging = true;
        let (paths, post) = (self.office.paths.clone(), self.office.post.clone());
        spawn("cloud-purge", move || {
            let purged = purge::run(&paths, &account, &target);
            drop(target);
            post.own(Mail::Purged(purged));
        });
    }

    fn was_purged(&mut self, purged: Result<Vec<ClipId>, String>, moves: &mut Moves<Mail>) {
        self.is_purging = false;
        match purged {
            Ok(gone) => {
                tracing::info!("{} clips are no longer in Backspin Cloud.", gone.len());
                self.purged = Some(Purged { deletion_at: self.storage.deletion_at });
                for clip in gone {
                    moves.clip_changed(clip);
                }
                moves.look_again();
            }
            Err(why) => tracing::warn!("The stored clips could not be listed: {why}"),
        }
    }

    fn on_news(&mut self, news: News, moves: &mut Moves<Mail>) {
        match news {
            News::SignInEnded => {
                self.signed_out(Some(kept!("note.ended")), moves);
            }
            News::Gone => self.is_purge_due = true,
            News::Changed => self.next_read = self.now(),
            News::Menu => {
                let now = self.now();
                if self.trouble.is_none() && self.read_at.is_some_and(|at| now.since(at) >= MENU) {
                    self.next_read = now;
                }
            }
            News::NoRoom(room) => {
                let until = self.now() + AGAIN;
                self.shortage = Some(Shortage { room, until, is_tried: false });
            }
        }
    }

    fn model(&self, status: &Status, is_paused: bool) -> Model {
        let stand = match &self.account {
            _ if self.attempt.is_some() => Stand::Browser,
            _ if !self.is_signed_in() => Stand::Out,
            None => Stand::Unread,
            Some(account) => match &account.plan {
                None => Stand::NoPlan,
                Some(plan) if plan.status == PlanStatus::Ended => Stand::Ended {
                    until: self
                        .storage
                        .deletion_at
                        .map(|at| time_text::date(at, utc_offset_minutes())),
                    is_due: self
                        .storage
                        .deletion_at
                        .is_some_and(|at| at <= self.office.ways.clock.wall_now()),
                },
                Some(plan) => Stand::Running {
                    payment_failed: plan.status == PlanStatus::PaymentFailed,
                    used: self.storage.used_bytes,
                    limit: self.storage.limit_bytes.unwrap_or(plan.gigabytes * 1_000_000_000),
                    room: match &self.shortage {
                        None => Room::Fits,
                        Some(shortage) if shortage.room.is_held => Room::Held,
                        Some(_) => Room::Full,
                    },
                },
            },
        };
        Model {
            stand,
            email: self.account.as_ref().map(|account| account.email.clone()),
            note: self.note.as_ref().map(Kept::said),
            trouble: self.trouble.as_ref().map(Kept::said),
            adding: self.looks.adding,
            missing: self.looks.looked.missing,
            not_added: self.looks.looked.why.as_ref().map(Kept::said),
            leaving: self.leaving,
            can_share: self.account.as_ref().is_some_and(Account::can_share),
            settings: self.settings.clone(),
            status: status.clone(),
            is_paused,
        }
    }
}

impl Desk for CloudDesk {
    type Mail = Mail;

    const SWEEP: bsp_addon_kit::copies::Sweep = sweep;
    /// The service takes no checksum of a whole object.
    const CHECKSUM: bool = false;

    fn rules(&self) -> CloudSettings {
        self.settings.as_rules()
    }

    fn target_id(&self) -> TargetId {
        // Before the first sign-in no clip goes and no sidecar names this one.
        self.settings.account.clone().unwrap_or_else(|| account_id(""))
    }

    fn label(&self) -> Option<String> {
        (self.is_signed_in() && self.has_running_plan()).then(|| LABEL.to_owned())
    }

    fn after_upload(&self) -> AfterUpload {
        self.settings.after_upload
    }

    fn closed(&self) -> Option<WaitReason> {
        match () {
            () if !self.is_signed_in() => Some(WaitReason::NoTarget),
            () if self.account.is_none() => Some(WaitReason::NotTested),
            () if !self.has_running_plan() => Some(WaitReason::KeysMissing),
            () => None,
        }
    }

    fn line_closed(&self) -> Option<WaitReason> {
        let now = self.now();
        if let Some((asked, closed)) = self.line.get()
            && now.since(asked) < LINE_HOLDS
        {
            return closed;
        }
        let closed = match (self.office.world.connection)() {
            Ok(line) if !line.internet => Some(WaitReason::Offline),
            Ok(line) if line.metered => Some(WaitReason::Metered),
            Ok(_) => None,
            Err(error) => {
                tracing::debug!("Windows does not tell the connection: {error}");
                None
            }
        };
        self.line.set(Some((now, closed)));
        closed
    }

    fn waits_text(&self, reason: WaitReason) -> Text {
        match reason {
            WaitReason::NoTarget => text!("waits.signed_out"),
            WaitReason::NotTested if self.trouble.is_some() => text!("waits.no_answer"),
            WaitReason::NotTested => text!("waits.unread"),
            WaitReason::KeysMissing => text!("waits.no_plan"),
            WaitReason::NoRecorder => text!("waits.no_recorder"),
            other => other.message(),
        }
    }

    fn badge(&self, reason: WaitReason) -> &'static str {
        match reason {
            WaitReason::NoTarget => t!("badge.signed_out"),
            WaitReason::NotTested => t!("badge.unread"),
            WaitReason::KeysMissing => t!("badge.no_plan"),
            other => other.badge(),
        }
    }

    fn target(&self) -> Result<Arc<dyn Target>, Kept> {
        Ok(Arc::new(CloudTarget::new(self.office.ways.clone())))
    }

    fn reload(&mut self) {
        self.settings = settings::load(&self.office.paths).settings;
    }

    fn on(&mut self, mail: Mail, moves: &mut Moves<Mail>) {
        match mail {
            Mail::View(ask) => self.on_ask(ask, moves),
            Mail::News(news) => self.on_news(news, moves),
            Mail::SignIn(outcome) => self.signed_in(outcome, moves),
            Mail::Read(read) => self.was_read(read, moves),
            Mail::Purged(purged) => self.was_purged(purged, moves),
            Mail::Look(step) => self.on_look(step, moves),
            Mail::SignedOut => {
                if self.signing_out.take() == Some(SigningOut::SignIn) {
                    self.sign_in();
                }
            }
            Mail::NoBrowser(error) => {
                let why = kept!("note.no_browser", error = error.to_string());
                moves.problem(why.clone());
                self.note = Some(why);
            }
        }
    }

    fn round(&mut self, moves: &mut Moves<Mail>) {
        let now = self.now();
        if self.attempt.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.attempt = None;
            self.note = Some(kept!("note.nobody_back"));
        }
        if now >= self.next_read {
            self.read();
        }
        if let Some(shortage) = &mut self.shortage
            && now >= shortage.until
        {
            shortage.until = now + AGAIN;
            shortage.is_tried = true;
            moves.go_on();
        }
    }

    fn is_due(&self) -> bool {
        self.is_signed_in() && !self.is_purging && self.is_purge_due
    }

    /// Copies go on beside a read.
    fn is_busy(&self) -> bool {
        false
    }

    fn start_due(&mut self, _moves: &mut Moves<Mail>) {
        self.purge();
    }

    fn next_look(&self) -> Option<TimeSpan> {
        let read = self.is_signed_in().then_some(self.next_read);
        let attempt = self.attempt.as_ref().map(|(_, until)| *until);
        let again = self.shortage.as_ref().map(|shortage| shortage.until);
        let next = [read, attempt, again].into_iter().flatten().min()?;
        Some(next.since(self.now()).max(TimeSpan::from_secs(1)))
    }

    fn copy_ended(&mut self, _moves: &mut Moves<Mail>) {
        self.next_read = self.now();
        // The news of a clip that did not fit came before its end.
        self.shortage.take_if(|shortage| shortage.is_tried);
    }

    fn space(&self) -> Option<Space> {
        let limit = self.storage.limit_bytes.filter(|_| self.has_running_plan())?;
        let full = self.shortage.as_ref().is_some_and(|shortage| !shortage.room.is_held);
        Some(Space { used: self.storage.used_bytes, limit, full })
    }

    fn links(&self) -> Links {
        self.office.shares.links()
    }

    fn can_delete(&self) -> Option<bool> {
        Some(true)
    }

    fn show(&mut self, status: &Status, paused: bool) {
        *self.office.standing.lock().unwrap_or_else(PoisonError::into_inner) = Standing {
            // A sign-in may bring another account before its outcome is here.
            account: self.settings.account.clone().filter(|_| self.attempt.is_none()),
            takes_clips: self.is_signed_in() && self.has_running_plan(),
            can_share: self.is_signed_in() && self.account.as_ref().is_some_and(Account::can_share),
            link_quality: self.settings.link_quality,
        };
        let model = self.model(status, paused);
        *self.office.page.lock().unwrap_or_else(PoisonError::into_inner) = model;
    }
}

/// Runs `work` on a thread of its own, named `name`.
fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new().name(name.to_owned()).spawn(work);
    if let Err(error) = spawned {
        tracing::error!("The thread {name} did not start: {error}");
    }
}

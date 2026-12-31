//! What add-ons want: each operation from its start to its end.
//!
//! - **A ticket is used once**: an add-on that gives a second operation the number of an open one
//!   is ended like one that trapped, since nobody could say any more which of them is meant.
//! - **Permissions are checked here**, before anything starts, in `permission`; an address with a
//!   secret in it is known only when the request is built, and is checked there (`net::http`).
//! - **A click opens one thing** outside of Backspin ([`Core::opens`]).

use std::sync::Arc;
use std::time::Duration;

use backspin_contract::Blob;
use backspin_contract::link::{Answered, FromHost, JobState, Who};
use backspin_contract::message::{Changed, FromAddon, ToAddon};
use backspin_contract::op::{ClipOp, Fault, FaultKind, MediaOp, Op, RecorderOp, Target};
use bsp_i18n::t;

use super::asks::Asker;
use super::interfaces::Caller;
use super::times::Due;
use super::{Core, Event, Then};
use crate::keep::By;
use crate::library::fault;
use crate::net::{http, offer, sign_in};
use crate::points::Asked;
use crate::runner::clicks::Click;
use crate::runner::mail::Letter;
use crate::work::{Cancel, Key, Pool, Work};
use crate::{files, keep, permission};

/// Operations one add-on may have open.
const MOST_OPEN: usize = 512;

/// An operation an add-on waits for, and the click behind it.
pub(super) struct Opened {
    pub(super) doing: Doing,
    pub(super) by: Option<Click>,
}

/// What an open operation is.
pub(super) enum Doing {
    /// Work on a thread, or a change of the library, which nothing stops half way.
    Work(Arc<Cancel>),
    /// A video nobody waits for, with what to begin again after a game.
    Media(Arc<Cancel>, MediaOp),
    /// The same, waiting for the end of the game.
    Held(MediaOp),
    /// A question the app has.
    Asked(u64),
    Sleep(Due),
    /// A line in the activity list.
    Job(u64),
    /// Another add-on answers it.
    Call(u64),
    /// It hears what others give to a point (`points`).
    Point,
    /// The recorder does it, under this name (`FromHost::Order`).
    Order(String),
}

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for operations")]
impl Core {
    pub(super) fn said(&mut self, id: &str, run: u64, by: Option<Click>, said: Vec<FromAddon>) {
        let Some(up) = self.current(id, run).and_then(|own| own.up.as_ref()) else { return };
        up.mail.was_read();
        self.behind = by;
        self.does(id, run, said);
        self.behind = None;
    }

    fn does(&mut self, id: &str, run: u64, said: Vec<FromAddon>) {
        let mut recorder = Vec::new();
        for said in said {
            match said {
                FromAddon::Do { ticket, op } => {
                    let key = Key { addon: id.to_owned(), run, ticket };
                    if self.open.contains_key(&key) {
                        let why = format!("it used the ticket {} a second time", ticket.0);
                        return self.ended(id, run, Some(why), false);
                    }
                    self.start_op(key, op, &mut recorder);
                }
                FromAddon::Cancel(ticket) => {
                    self.cancel(&Key { addon: id.to_owned(), run, ticket });
                }
                FromAddon::Publish { topic, data } => {
                    if topic.starts_with("backspin/") {
                        tracing::warn!("{id} told `{topic}`, which only Backspin tells");
                    } else {
                        self.publish(&topic, &data, None);
                    }
                }
                FromAddon::Returned { call, result } => {
                    let is_its = self.calls.get(&call).is_some_and(|own| own.provider == id);
                    if let Some(own) = is_its.then(|| self.calls.remove(&call)).flatten() {
                        if let Caller::Recorder(client, ask) = own.caller {
                            // What it said in this step and the answer are one.
                            let (addon, ops) = (id.to_owned(), std::mem::take(&mut recorder));
                            let answer = Some(Answered { ask, result });
                            self.send(client, &FromHost::Step { addon, ops, answer });
                        } else {
                            self.step(id, &mut recorder);
                            self.returned(own.caller, result);
                        }
                    }
                }
                FromAddon::Failed { what, text, detail } => {
                    tracing::warn!("{id}: `{what}` failed: {detail}");
                    self.say_at_the_tray(id, &text, true);
                    self.windows_hear(&FromHost::Failed {
                        addon: id.to_owned(),
                        what,
                        text,
                        detail,
                    });
                }
                // The log has it already.
                FromAddon::Log { level, text } => self.tools_hear(id, level, text),
                // The first says nothing the package does not; the other never comes this far.
                FromAddon::Setup { .. } | FromAddon::Shown { .. } => {}
            }
        }
        self.step(id, &mut recorder);
    }

    /// Gives the recorder what one step of an add-on said, as one.
    fn step(&self, id: &str, ops: &mut Vec<RecorderOp>) {
        if !ops.is_empty() {
            let (addon, ops) = (id.to_owned(), std::mem::take(ops));
            self.to_recorder(&FromHost::Step { addon, ops, answer: None });
        }
    }

    /// Starts an operation, or answers it at once. What the recorder is told of a running game
    /// goes to `recorder`, so one step stays together.
    #[expect(clippy::too_many_lines, reason = "one arm for each operation")]
    fn start_op(&mut self, key: Key, op: Op, recorder: &mut Vec<RecorderOp>) {
        let is_opening = matches!(
            op,
            Op::Open(Target::Url(_) | Target::Folder(_)) | Op::Copy(_) | Op::SignIn(_)
        );
        if is_opening && !self.opens(&key.addon) {
            let text = "It may open or copy one thing for each click of the user";
            return self.answer(&key, Err(fault(FaultKind::NotAllowed, text)));
        }
        let is_waited_for = self.is_waited_for();
        let Some(own) = self.addons.get(&key.addon) else { return };
        if let Err(refused) = permission::check(&own.package, &own.choice.refused, &own.keep, &op) {
            tracing::warn!("{}: {refused}", key.addon);
            return self.answer(&key, Err(refused));
        }
        if self.open.keys().filter(|open| open.addon == key.addon).count() >= MOST_OPEN {
            let text = "It has too much open already";
            return self.answer(&key, Err(fault(FaultKind::Busy, text)));
        }
        match op {
            Op::Sleep(span) => {
                let after = Duration::from_millis(u64::try_from(span.millis()).unwrap_or(0));
                match self.times.add(self.now(), after, Then::Wake(key.clone())) {
                    Some(due) => self.doing(&key, Doing::Sleep(due)),
                    None => {
                        self.answer(&key, Err(fault(FaultKind::Failed, "Nobody waits so long")));
                    }
                }
            }
            Op::SaveSettings { game, value } => {
                let written = own.keep.change_settings(game.as_deref(), &value, By::AddOn);
                self.answer(&key, done(written));
                self.changed(&key.addon, Changed::Settings);
            }
            Op::ForgetSecret { name } => {
                let written = own.keep.set_secret(&name, String::new());
                self.answer(&key, done(written));
                self.changed(&key.addon, Changed::Settings);
                self.storage_changed(&key.addon);
            }
            Op::Clips(op) => self.start_change(key, op),
            Op::Http(request) => {
                let own = own.for_requests(is_waited_for);
                let media = Arc::clone(&self.parts.media);
                let shared = Arc::clone(&self.parts.shared);
                self.work(key, move |work| http::send(request, &own, &shared.lines, &*media, work));
            }
            Op::ReadFile { root, path } => {
                self.work(key, move |_| files::read_in(&root, &path));
            }
            Op::ListFiles { root, path } => {
                self.work(key, move |_| files::list_in(&root, &path));
            }
            Op::Offer { file, title } => {
                let media = Arc::clone(&self.parts.media);
                self.work(key, move |work| {
                    offer::serve(&http::path_of(&file, &*media, work)?, &title, work)
                });
            }
            Op::Job { .. } | Op::JobProgress { .. } => self.start_job(&key, op),
            // Giving a file back costs a game nothing, and until then it lies on the drive.
            Op::Media(op) if !is_waited_for && !matches!(op, MediaOp::GiveBack { .. }) => {
                self.hold(key, op);
            }
            Op::Media(op) => {
                let cancel = Arc::new(Cancel::default());
                self.doing(&key, Doing::Work(Arc::clone(&cancel)));
                self.make(key, cancel, op);
            }
            Op::Recorder(op) => self.start_order(&key, op, recorder),
            Op::Storage(op) => self.storage_op(key, op),
            op if op.opens_address().is_some() && own.keep.knows_user() => {
                let own = own.for_requests(is_waited_for);
                self.work(key, move |work| {
                    let address = op.opens_address().unwrap_or_default();
                    let op = match (own.may_tell(address, "browser", work), op) {
                        (Ok(()), op) => op,
                        // Its words stay on this PC, so it says them without the button.
                        (Err(_no), Op::Tell { text, tone, asks_again, .. }) => {
                            Op::Tell { text, tone, opens: None, asks_again }
                        }
                        (Err(no), _) => return Err(no),
                    };
                    work.ask_app(op)?;
                    Ok(Blob::default())
                });
            }
            Op::SignIn(service) => {
                let own = own.for_requests(is_waited_for);
                // The user began anew: the page of the last one leads nowhere.
                if let Some(last) = self.signing.insert(key.addon.clone(), key.clone())
                    && let Some(Opened { doing: Doing::Work(cancel), .. }) = self.open.get(&last)
                {
                    cancel.set();
                }
                self.work(key, move |work| sign_in::sign_in(service, &own, work));
            }
            Op::LeadOn { secret, page } => {
                let own = own.for_requests(is_waited_for);
                self.work(key, move |_| {
                    if let Some(page) = &page {
                        own.may_dial(page)?;
                    }
                    own.keep.sign_ins().lead_on(&secret, page);
                    Ok(Blob::default())
                });
            }
            Op::OpenAgain { secret } => {
                let page = own.keep.sign_ins().open_again(&secret);
                self.work(key, move |work| {
                    // It ended meanwhile, which its own answer says.
                    let Some(page) = page else { return Ok(Blob::default()) };
                    work.ask_app(Op::Open(Target::Url(page))).map(|()| Blob::default())
                });
            }
            Op::SignOut { secret } => {
                own.keep.sign_ins().leaves(&secret);
                let own = own.for_requests(is_waited_for);
                self.work(key, move |work| {
                    own.keep.sign_out(&secret, &|url| own.may_dial(url));
                    work.send(Event::SecretChanged(work.addon().to_owned()));
                    Ok(Blob::default())
                });
            }
            Op::Call { interface, method, args, shape } => {
                self.call(key, interface, method, args, shape);
            }
            Op::Point { point, about, within } => {
                self.read_point(&key, Asked { point, about, within });
            }
            // Its thread kept them already.
            Op::Save { .. } | Op::KeepPicture { .. } => {}
            Op::AskSecret { .. }
            | Op::Confirm { .. }
            | Op::Tell { .. }
            | Op::Open(_)
            | Op::Copy(_)
            | Op::PickFolder { .. }
            | Op::Sheet { .. }
            | Op::CloseSheet { .. } => self.ask_app(key, op),
        }
    }

    /// A change of clips goes to the library, a picture through where pictures are decoded.
    fn start_change(&mut self, key: Key, op: ClipOp) {
        match op {
            ClipOp::SetPicture { clip, picture } => {
                let (shared, librarian) =
                    (Arc::clone(&self.parts.shared), self.parts.librarian.clone());
                self.work(key, move |work| {
                    shared.pictures.set(work.addon(), clip, &picture)?;
                    librarian.touched(vec![clip]);
                    Ok(Blob::default())
                });
            }
            // The app deletes with its own question.
            ClipOp::Delete(_) => self.ask_app(key, Op::Clips(op)),
            op => {
                self.doing(&key, Doing::Work(Arc::default()));
                let (events, addon) = (self.parts.events.clone(), key.addon.clone());
                let done = move |result| {
                    let _ending = events.send(Event::Finished { key, result });
                };
                self.parts.librarian.change(&addon, op, done);
            }
        }
    }

    fn start_job(&mut self, key: &Key, op: Op) {
        match op {
            Op::Job { title } => {
                let id = self.next_number();
                let state = JobState { id, addon: key.addon.clone(), title, ..JobState::default() };
                self.jobs.insert(id, (key.clone(), state));
                self.doing(key, Doing::Job(id));
                self.is_told_jobs = false;
            }
            Op::JobProgress { job, part, text } => {
                let of = Key { ticket: job, ..key.clone() };
                if let Some(Opened { doing: Doing::Job(job), .. }) = self.open.get(&of)
                    && let Some((_, state)) = self.jobs.get_mut(job)
                {
                    state.part = part.or(state.part);
                    if !text.is_empty() || part.is_none() {
                        state.text = text;
                    }
                    self.is_told_jobs = false;
                }
                self.answer(key, Ok(Blob::default()));
            }
            _ => {}
        }
    }

    /// What is told of a running game goes to `step`, the rest is an order of its own.
    fn start_order(&mut self, key: &Key, op: RecorderOp, step: &mut Vec<RecorderOp>) {
        if matches!(
            op,
            RecorderOp::Now { .. } | RecorderOp::Moments(_) | RecorderOp::Bookmark { .. }
        ) {
            step.push(op);
            return self.answer(key, Ok(Blob::default()));
        }
        let Some(recorder) = self.newest(Who::Recorder) else {
            let text = t!("recorder.off");
            return self.answer(key, Err(fault(FaultKind::Unreachable, text)));
        };
        // It never passes what was said before it.
        self.step(&key.addon, step);
        let order = format!("{}-{}-{}", key.addon, key.run, key.ticket.0);
        let addon = key.addon.clone();
        self.orders.insert(order.clone(), key.clone());
        self.doing(key, Doing::Order(order.clone()));
        self.send(recorder, &FromHost::Order { order, addon, op });
    }

    /// Opens an operation.
    pub(super) fn doing(&mut self, key: &Key, doing: Doing) {
        self.open.insert(key.clone(), Opened { doing, by: self.behind });
    }

    /// Does something on a thread of its own.
    fn work(&mut self, key: Key, job: impl FnOnce(&Work) -> Result<Blob, Fault> + Send + 'static) {
        let cancel = Arc::new(Cancel::default());
        self.doing(&key, Doing::Work(Arc::clone(&cancel)));
        self.begin(&self.lanes.quick, key, cancel, job);
    }

    /// Begins `op` in its line.
    pub(super) fn make(&self, key: Key, cancel: Arc<Cancel>, op: MediaOp) {
        let media = Arc::clone(&self.parts.media);
        self.begin(self.lanes.of_media(&op), key, cancel, move |work| media.run(op, work));
    }

    fn begin(
        &self,
        lane: &Pool,
        key: Key,
        cancel: Arc<Cancel>,
        job: impl FnOnce(&Work) -> Result<Blob, Fault> + Send + 'static,
    ) {
        let library = self.parts.shared.library.clone();
        let work = Work::new(key.clone(), cancel, self.parts.events.clone(), library);
        let own = key.addon.clone();
        lane.run(&own, move || {
            let result = if work.is_cancelled() { Err(Fault::default()) } else { job(&work) };
            // Nobody wants it any more, or it begins again after the game.
            if !work.is_cancelled() {
                work.send(Event::Finished { key, result });
            }
        });
    }

    /// Whether the user waits for what an add-on says right now.
    pub(super) fn is_waited_for(&self) -> bool {
        self.behind.is_some_and(|click| click.is_waited_for)
    }

    /// Whether the click behind an operation still has its opening, which is used up now.
    fn opens(&mut self, id: &str) -> bool {
        let click = self.behind.filter(|click| click.is_waited_for);
        let up = self.addons.get_mut(id).and_then(|own| own.up.as_mut());
        let (Some(up), Some(click)) = (up, click) else { return false };
        let before = up.openings.len();
        up.openings.retain(|own| *own != click.number);
        up.openings.len() < before
    }

    /// Answers an operation that was never open.
    pub(super) fn answer(&self, key: &Key, result: Result<Blob, Fault>) {
        self.mail(key, ToAddon::Done { ticket: key.ticket, result });
    }

    pub(super) fn mail(&self, key: &Key, message: ToAddon) {
        self.post(key, Letter::Message(message));
    }

    /// Gives something to the start that has the operation, while it lives.
    pub(super) fn post(&self, key: &Key, letter: Letter) {
        let up = self.addons.get(&key.addon).and_then(|own| own.up.as_ref());
        if let Some(up) = up.filter(|up| up.run == key.run) {
            up.mail.send(letter);
        }
    }

    /// An open operation ended; one nobody waits for any more is nothing.
    pub(super) fn finish(&mut self, key: &Key, result: Result<Blob, Fault>) {
        let Some(Opened { doing, .. }) = self.open.remove(key) else { return };
        if let Err(fault) = &result {
            tracing::info!("{}: an operation did not work: {fault}", key.addon);
        }
        match doing {
            Doing::Job(job) => {
                self.jobs.remove(&job);
                self.is_told_jobs = false;
            }
            Doing::Order(order) => drop(self.orders.remove(&order)),
            _ => {}
        }
        self.answer(key, result);
    }

    /// Nobody wants an operation any more.
    pub(super) fn cancel(&mut self, key: &Key) {
        // Work that asked the user takes its question along.
        let of_work = self.asks.iter().find_map(|(ask, own)| match &own.asker {
            Asker::Work(own, _) if own == key => Some(*ask),
            _ => None,
        });
        if let Some(ask) = of_work {
            self.close_ask(ask);
        }
        match self.open.remove(key).map(|own| own.doing) {
            Some(Doing::Work(cancel) | Doing::Media(cancel, _)) => cancel.set(),
            Some(Doing::Asked(ask)) => self.close_ask(ask),
            Some(Doing::Job(job)) => {
                self.jobs.remove(&job);
                self.is_told_jobs = false;
            }
            Some(Doing::Call(call)) => {
                self.calls.remove(&call);
            }
            Some(Doing::Order(order)) => {
                self.orders.remove(&order);
                self.to_recorder(&FromHost::Release(order));
            }
            Some(Doing::Point) => self.leave_point(key),
            Some(Doing::Sleep(due)) => self.times.cancel(due),
            Some(Doing::Held(_)) | None => {}
        }
    }

    /// The user stops a job: its ticket ends, and the add-on ends the work that holds it.
    pub(super) fn cancel_job(&mut self, job: u64) {
        if let Some((key, _)) = self.jobs.get(&job).cloned() {
            self.finish(&key, Err(fault(FaultKind::Declined, "The user stopped it")));
        }
    }
}

fn done(written: std::io::Result<()>) -> Result<Blob, Fault> {
    written.map(|()| Blob::default()).map_err(|error| keep::fault_of("It", &error))
}

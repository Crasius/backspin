//! The tasks of the add-on: each runs to its next wait, and goes on when the answer it waits for is
//! there.

use std::collections::{BTreeSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Wake, Waker};

use backspin_contract::Blob;
use backspin_contract::message::Ticket;
use backspin_contract::op::{Fault, FaultKind};

use super::{Owners, failed, held, next, owned, owners, points, with, working_at};
use crate::action::Task;
use crate::error::{Error, Result};

/// A task with what the user started it by, for the words of its error.
pub(super) struct Job {
    pub(super) what: String,
    pub(super) work: Pin<Box<dyn Future<Output = Result>>>,
    /// For whom it goes on.
    owners: Option<Owners>,
}

#[derive(Default)]
pub(super) struct Waiting {
    pub(super) result: Option<std::result::Result<Blob, Fault>>,
    pub(super) progress: VecDeque<Blob>,
    pub(super) waker: Option<Waker>,
}

/// The tasks that can go on. A waker must be `Send`, although nothing here leaves the thread.
#[derive(Default)]
pub(super) struct Awake(pub(super) Mutex<BTreeSet<u64>>);

struct Wakes(u64, Arc<Awake>);

impl Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.1.0.lock().unwrap_or_else(PoisonError::into_inner).insert(self.0);
    }
}

pub(super) fn poll(id: u64) {
    let Some(mut job) = with(|own| own.tasks.borrow_mut().remove(&id)) else { return };
    let waker = Waker::from(Arc::new(Wakes(id, with(|own| Arc::clone(&own.awake)))));
    with(|own| own.polling.set(Some(id)));
    let polled = owned(job.owners.clone(), || {
        working_at(&job.what, || job.work.as_mut().poll(&mut Context::from_waker(&waker)))
    });
    with(|own| own.polling.set(None));
    match polled {
        Poll::Pending => with(|own| {
            own.tasks.borrow_mut().insert(id, job);
        }),
        Poll::Ready(Ok(())) => {}
        Poll::Ready(Err(error)) => failed(job.what, &error),
    }
}

/// Runs a task to its first wait, and on from there when it is woken.
pub(crate) fn spawn(what: impl Into<String>, task: Option<Task>) -> Option<u64> {
    let work = task?;
    let id = next();
    with(|own| {
        own.tasks.borrow_mut().insert(id, Job { what: what.into(), work, owners: owners() });
        own.awake.0.lock().unwrap_or_else(PoisonError::into_inner).insert(id);
    });
    Some(id)
}

/// Whether a task is not done yet; the one that runs right now is not.
pub(super) fn is_at_work(id: u64) -> bool {
    with(|own| own.polling.get() == Some(id) || own.tasks.borrow().contains_key(&id))
}

/// Ends a task where it waits; what it holds is dropped.
pub(crate) fn cancel(id: u64) {
    let job = with(|own| own.tasks.borrow_mut().remove(&id));
    drop(job);
}

/// The task that runs right now ends when the user stops the job `ticket`.
pub(crate) fn watch(ticket: Ticket) {
    with(|own| {
        if let Some(task) = own.polling.get() {
            own.watched.borrow_mut().insert(ticket, task);
        }
    });
}

pub(super) fn done(ticket: Ticket, result: std::result::Result<Blob, Fault>) {
    if let Err(fault) = &result
        && points::is_refused(ticket, fault)
    {
        return;
    }
    points::asks_again();
    let task = with(|own| own.watched.borrow_mut().remove(&ticket));
    let is_stopped = matches!(&result, Err(fault) if fault.kind == FaultKind::Declined);
    ended(ticket, result);
    if let Some(task) = task.filter(|_| is_stopped) {
        cancel(task);
    }
}

fn ended(ticket: Ticket, result: std::result::Result<Blob, Fault>) {
    let Some(waiting) = with(|own| own.waiting.borrow().get(&ticket).cloned()) else {
        let what = with(|own| own.ordered.borrow_mut().remove(&ticket));
        if let (Some(what), Err(fault)) = (what, result) {
            held::unheard(what, &Error::from(fault));
        }
        return;
    };
    let mut waiting = waiting.borrow_mut();
    waiting.result = Some(result);
    if let Some(waker) = waiting.waker.take() {
        waker.wake();
    }
}

pub(super) fn progress(ticket: Ticket, data: Blob) {
    if points::hears(ticket, &data) {
        return;
    }
    let Some(waiting) = with(|own| own.waiting.borrow().get(&ticket).cloned()) else { return };
    let mut waiting = waiting.borrow_mut();
    waiting.progress.push_back(data);
    if let Some(waker) = waiting.waker.take() {
        waker.wake();
    }
}

//! An operation the add-on waits for, as a future.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll};

use backspin_contract::Blob;
use backspin_contract::answer::{self, Kind};
use backspin_contract::message::{FromAddon, Ticket};
use backspin_contract::op::{Fault, FaultKind, Op};

use super::{Runtime, Waiting, current, is_refused, next, say, with};
use crate::error::{Error, Result};
use crate::jobs::Progress;

/// An operation the app works on. Awaiting it gives its result, dropping it cancels it.
pub struct Ask<R> {
    ticket: Ticket,
    /// Whose ticket it is: another add-on can be the current one when this is dropped, and the
    /// runtime can be gone.
    runtime: Weak<Runtime>,
    waiting: Rc<RefCell<Waiting>>,
    read: Read<R>,
}

/// What makes a result of its bytes.
type Read<R> = Box<dyn Fn(Blob) -> Result<R>>;

impl<R> Ask<R> {
    /// The next word on how it goes, before its result.
    pub(crate) async fn progress<P>(&mut self, kind: Kind<P>) -> Option<P> {
        let blob = std::future::poll_fn(|cx| {
            let mut waiting = self.waiting.borrow_mut();
            if let Some(data) = waiting.progress.pop_front() {
                return Poll::Ready(Some(data));
            }
            if waiting.result.is_some() {
                return Poll::Ready(None);
            }
            waiting.waker = Some(cx.waker().clone());
            Poll::Pending
        });
        kind.read(&blob.await?).ok()
    }

    /// Waits for the result and shows how far it is until then.
    pub(crate) async fn with_progress(mut self, shown: Option<Progress>) -> Result<R> {
        if let Some(shown) = shown {
            while let Some(part) = self.progress(answer::PART).await {
                shown.part(part);
            }
        }
        self.await
    }

    pub(crate) fn ticket(&self) -> Ticket {
        self.ticket
    }
}

impl<R> Future for Ask<R> {
    type Output = Result<R>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut waiting = self.waiting.borrow_mut();
        let Some(result) = waiting.result.take() else {
            waiting.waker = Some(cx.waker().clone());
            return Poll::Pending;
        };
        // Dropping it now cancels nothing.
        waiting.result = Some(Ok(Blob::default()));
        Poll::Ready(result.map_err(Error::from).and_then(|blob| (self.read)(blob)))
    }
}

impl<R> Drop for Ask<R> {
    fn drop(&mut self) {
        let Some(own) = self.runtime.upgrade() else { return };
        own.waiting.borrow_mut().remove(&self.ticket);
        own.watched.borrow_mut().remove(&self.ticket);
        if self.waiting.borrow().result.is_none() {
            own.out.borrow_mut().push(FromAddon::Cancel(self.ticket));
        }
    }
}

/// Has the app do something and waits for what it answers.
pub(crate) fn work<R: 'static>(op: Op, kind: Kind<R>) -> Ask<R> {
    start(op, Box::new(move |blob| Ok(kind.read(&blob)?)))
}

/// Calls another add-on. What comes back is still its bytes.
pub(crate) fn call(op: Op) -> Ask<Blob> {
    start(op, Box::new(Ok))
}

/// [`work`] whose end says nothing.
pub(crate) fn work_only(op: Op) -> Ask<()> {
    start(op, Box::new(|_| Ok(())))
}

fn start<R>(op: Op, read: Read<R>) -> Ask<R> {
    let runtime = current();
    let ticket = Ticket(next());
    let waiting = Rc::new(RefCell::new(Waiting::default()));
    if is_refused(&op) {
        let text = "A view cannot start work".to_owned();
        waiting.borrow_mut().result = Some(Err(Fault { kind: FaultKind::NotAllowed, text }));
        return Ask { ticket, runtime, waiting, read };
    }
    with(|own| own.waiting.borrow_mut().insert(ticket, Rc::clone(&waiting)));
    say(FromAddon::Do { ticket, op });
    Ask { ticket, runtime, waiting, read }
}

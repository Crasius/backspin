//! The recorder: save a clip, set a mark, record for a while.
//!
//! ```ignore
//! // Refused while the user records.
//! let recording = recorder::record(&run, "Ranked game").await?;
//! // ... it goes on until `recording` is dropped
//! ```

use backspin_contract::clip::{Span, Time};
use backspin_contract::message::GameRun;
use backspin_contract::op::{Happened, Op, RecorderOp};
use backspin_contract::{Blob, answer};

use crate::clips::Fact;
use crate::error::Result;
use crate::run::{self, Ask};
use crate::words::t;

/// Saves what just happened as a clip, as the key does.
pub async fn save_clip() -> Result {
    run::work_only(Op::Recorder(RecorderOp::SaveClip { length: None })).await
}

/// Saves the last `length`.
pub async fn save_last(length: Span) -> Result {
    run::work_only(Op::Recorder(RecorderOp::SaveClip { length: Some(length) })).await
}

/// A mark at this point of whatever is being recorded.
pub fn bookmark(label: impl Into<String>) {
    run::order(Op::Recorder(RecorderOp::Bookmark { label: label.into() }));
}

/// A recording of this add-on; dropping it ends it.
#[must_use = "dropping it ends the recording"]
pub struct Recording(Ask<()>);

impl Recording {
    /// Waits until it ends by itself: the game closed, or the user stopped it.
    pub async fn ended(self) -> Result {
        self.0.await
    }
}

/// Records this run of a game from now on ([`crate::app::run_of`]), and never another one: when it
/// is over by then, this is an error. The user's own recording goes first: while one runs, or
/// another game is in front, this is an error too ([`crate::interface::FaultKind::Busy`]), and it
/// never ends one.
pub async fn record(run: &GameRun, title: impl Into<String>) -> Result<Recording> {
    let order = RecorderOp::Record { run: run.id, title: title.into() };
    let mut ask = run::work_only(Op::Recorder(order));
    if ask.progress(answer::RECORDS).await.is_some() {
        return Ok(Recording(ask));
    }
    ask.await?;
    Err(crate::Error::new(t!("no.recording")))
}

/// What the game says now. The recorder writes it into every clip it cuts from here on, so a
/// saved clip knows its match without anybody being asked.
pub fn now<F: Fact>(fact: &F) {
    if let Some(value) = run::written(F::NAME, fact) {
        run::order(Op::Recorder(RecorderOp::Now { name: F::NAME.to_owned(), value }));
    }
}

/// The game no longer says anything of this: the match is over.
pub fn no_longer<F: Fact>() {
    let (name, value) = (F::NAME.to_owned(), Blob::default());
    run::order(Op::Recorder(RecorderOp::Now { name, value }));
}

/// Something happened in the game: one of the kinds it declared, at a time.
pub fn happened(kind: &str, at: Time) {
    let moment = Happened { kind: kind.to_owned(), at, value: 0.0 };
    run::order(Op::Recorder(RecorderOp::Moments(vec![moment])));
}

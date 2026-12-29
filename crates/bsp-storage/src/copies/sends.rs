//! Clips that a job of the storage's own needs at the place (`super::hands`): the job waits on its
//! thread for one word ([`Sending`]), and the control thread gives it ([`Sends`]).
//!
//! The control thread uploads such a clip as one the user asked for and looks after each of its
//! rounds what became of it: still asked for or on its way, the job waits on; held by a gate that
//! only the user or time opens, it hears why at once and the ask goes, because a clip that went
//! up hours later without its job would surprise; else the ask was answered, and the job looks
//! at the clip's sidecar itself. A program that ends drops the word, which the job hears as a
//! failure. Meanwhile it hears what the clip's card shows of the upload ([`Upload`]).

use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use bsp_cloud::wait::StopSignal;
use bsp_i18n::{Kept, Text, text};
use bsp_ipc::storage::message::slot::{ClipSlot, Phase};
use bsp_model::ids::ClipId;

use super::mailbox::{Mail, Post};

type Word = Result<(), Kept>;

/// What a job hears whose wait the user ended.
const STOPPED: Text = text!("sends.stopped");

/// How the upload of a clip goes that a job waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Upload {
    /// So many bytes of so many went.
    Going(u64, u64),
    /// It waits for its turn or a gate, or it failed.
    Held,
}

pub(crate) type Hears = Arc<dyn Fn(Upload) + Send + Sync>;

/// A clip a job waits for.
pub(super) struct Sending {
    pub(super) clip: ClipId,
    hears: Hears,
    word: SyncSender<Word>,
}

/// The clips the jobs wait for (module doc).
#[derive(Default)]
pub(super) struct Sends(Vec<Sending>);

impl Sends {
    pub(super) fn wait_for(&mut self, sending: Sending) {
        self.0.push(sending);
    }

    /// The clips waited for.
    pub(super) fn clips(&self) -> Vec<ClipId> {
        self.0.iter().map(|sending| sending.clip).collect()
    }

    /// Tells every job what its clip's card shows.
    pub(super) fn show(&self, slots: &[ClipSlot]) {
        for sending in &self.0 {
            let clip = sending.clip.to_string();
            let Some(slot) = slots.iter().find(|slot| slot.clip == clip) else { continue };
            let (done, total) = slot.progress.map_or((0, 0), |own| (own.done, own.total));
            match slot.phase {
                Some(Phase::Going) => (sending.hears)(Upload::Going(done, total)),
                Some(Phase::Queued | Phase::Waiting | Phase::Failed) => {
                    (sending.hears)(Upload::Held);
                }
                Some(Phase::Done) | None => {}
            }
        }
    }

    /// Gives every job whose clip `clip` is the word `word`.
    pub(super) fn answer(&mut self, clip: ClipId, word: &Word) {
        for sending in self.0.extract_if(.., |sending| sending.clip == clip) {
            // A job that was stopped listens no more.
            let _stopped = sending.word.try_send(word.clone());
        }
    }
}

/// Has the control thread behind `post` send `clip` and blocks until its word or the stop; `hears`
/// how it goes.
pub(crate) fn send<M: Send + 'static>(
    post: &Post<M>,
    (clip, hears): (ClipId, Hears),
    stop: &StopSignal,
) -> Word {
    // The control thread's word and the stop's: neither waits for the other.
    let (word, answer): (SyncSender<Word>, Receiver<Word>) = sync_channel(2);
    post.send(Mail::Send(Sending { clip, hears, word: word.clone() }));
    let back = post.clone();
    stop.on_stop(move || {
        // The job may have gone on to its next step: then nobody listens.
        if word.try_send(Err(STOPPED.into())).is_ok() {
            back.send(Mail::Unsend(clip));
        }
    });
    answer.recv().unwrap_or_else(|_program_ends| Err(STOPPED.into()))
}

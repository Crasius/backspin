//! The line between a program and an export worker: the recorder's binary started with [`WORKER_ARG`].
//! It makes what the export jobs ([`super::export`]) and the media jobs ([`super::media`]) ask for.
//!
//! This is not the recorder's pipe. The worker is a process of its own, so a fault in an export never
//! ends the replay buffer, and it talks over its standard streams, one [`Line`] of JSON each:
//!
//! - **Standard input** carries the words of whoever started it ([`ToWorker`]): a job, and what is
//!   said to one. A job follows the one before when that has ended, so a queue pays once for the start of the
//!   process and the graphics card's driver in it. A job says how things stand for it ([`Standing`]), so
//!   one that was paused before it was asked for begins paused. A paused job gives the graphics card back
//!   at once and tells nothing until it is resumed or cancelled; resumed, it begins the pass it was in
//!   again.
//! - **Standard output** carries the notices of the job, of the kind the job has ([`JobNotice`]). The
//!   one with its result ends the job, not the worker.
//! - **Every line names its job** by a number that the asking side counts. A word that crosses the
//!   result of its job on the way reaches no other job. A notice of a job nobody asked for is a fault
//!   of the worker, which nobody hears any more.
//! - **The end of the input** cancels the job and ends the worker: whoever asked has no more jobs, or is
//!   gone and nobody would show the new file.
//!
//! `crate::worker` is the asking side.

use bsp_model::media_job::MediaJob;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::export::{ExportJob, ExportNotice};
use super::media::MediaNotice;

/// The argument that makes the recorder's binary a worker.
pub const WORKER_ARG: &str = "--worker";

/// One line, with the number of its job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line<T> {
    pub job: u64,
    pub says: T,
}

impl<T: Serialize> Line<T> {
    /// The text, without its line break.
    pub fn to_text(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }
}

impl<T: DeserializeOwned> Line<T> {
    /// The line of `text`; `None` when it is none (another version's, or noise).
    pub fn of_text(text: &str) -> Option<Self> {
        serde_json::from_str(text.trim()).ok()
    }
}

/// What a worker hears (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "body")]
pub enum ToWorker {
    /// Something to do, as things stand for it.
    Job {
        asks: Asked,
        stands: Standing,
    },
    /// Ends the job, which removes what it wrote.
    Cancel,
    Pause,
    Resume,
}

/// What a worker does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "body")]
pub enum Asked {
    /// Answered with [`ExportNotice`]s.
    Export(ExportJob),
    /// Answered with [`MediaNotice`]s.
    Media(MediaJob),
}

/// How things stand for a job as it is asked for: what was said to it by then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    #[default]
    Running,
    Paused,
    /// It is not begun; its result says so.
    Cancelled,
}

/// The notices of one kind of job.
pub trait JobNotice: Serialize + DeserializeOwned {
    /// Whether it is the job's result, after which nothing of the job follows.
    fn is_result(&self) -> bool;
}

impl JobNotice for ExportNotice {
    fn is_result(&self) -> bool {
        matches!(self, Self::Done { .. } | Self::Failed { .. })
    }
}

impl JobNotice for MediaNotice {
    fn is_result(&self) -> bool {
        matches!(self, Self::Made(_) | Self::Failed { .. })
    }
}

//! The messages between the add-on host and an export worker that makes something from clips: the
//! recorder's binary started with [`MEDIA_ARG`] and a job file (`bsp_model::media_job`), one
//! process per job. It joins parts of clips, copies a clip with other sound, or makes a picture of one
//! frame.
//!
//! It is the app's export worker with another kind of job, so everything beside the job and the
//! last word is as in [`super::export`]: standard input takes the same words, its end means
//! cancel, and standard output gives one [`MediaNotice`] per line. A copy for sharing is no job
//! of its own: it is an [`super::export::ExportJob`].

use bsp_model::media_job::MediaMade;
use serde::{Deserialize, Serialize};

use super::export::ExportFailure;

/// The argument before the job file's path.
pub const MEDIA_ARG: &str = "--media";
/// All of a job, in the parts [`MediaNotice::Progress`] counts.
pub const MEDIA_WHOLE: u32 = 1000;

/// What the worker tells the host (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "body")]
pub enum MediaNotice {
    /// How much is done, of [`MEDIA_WHOLE`]; it never falls.
    Progress(u32),
    /// The new file is written.
    Made(MediaMade),
    Failed {
        reason: ExportFailure,
        /// The worker's own words, for the log.
        detail: String,
    },
}

impl MediaNotice {
    /// The notice as one line, without its line break.
    pub fn to_line(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// The notice of one line; `None` for a line that is none (another version's, or noise).
    pub fn from_line(line: &str) -> Option<Self> {
        serde_json::from_str(line.trim()).ok()
    }
}

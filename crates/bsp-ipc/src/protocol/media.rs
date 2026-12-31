//! What an export worker tells of a job of the add-on host (`bsp_model::media_job`; the line is
//! [`super::worker`]): it joins parts of clips, copies a clip with other sound, or makes a picture of one
//! frame. A copy for sharing is no job of its own: it is an [`super::export::ExportJob`].

use bsp_model::media_job::MediaMade;
use serde::{Deserialize, Serialize};

use super::export::ExportFailure;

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

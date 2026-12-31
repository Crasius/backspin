//! What the uploads share whatever the place: the loop (`crate::copies`) runs on these parts for a
//! bucket, a folder of the user's own and addresses somebody else signed. Each rule stands here
//! once.
//!
//! | Module | What it is |
//! |---|---|
//! | [`gates`] | the facts of the gates, gathered cheapest first |
//! | [`recorder`] | the recorder's word on games as the game gate needs it |
//! | [`line`](mod@line) | the route to the place and the samples of its interface, for the quiet line |
//! | `count` | how many connections carry them, found while they go |
//! | [`jobs`] | the jobs on their worker threads: how many side by side, what a stop reaches |
//! | [`measure`] | when the speed test runs, and what becomes of its result |
//! | [`rates`] | the upload rate of each clip in flight |
//! | [`overview`] | what the add-on's page shows of all of it, how far a run is (`stretch`) included |

pub(crate) mod count;
pub mod gates;
pub mod jobs;
pub mod line;
pub mod measure;
pub mod overview;
pub mod rates;
pub mod recorder;

mod stretch;

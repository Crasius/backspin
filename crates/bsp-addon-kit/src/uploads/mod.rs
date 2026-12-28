//! What the uploads of an add-on share whatever its place and its loop: the add-on `cloud-s3` runs
//! a loop of its own on these parts, the kit's loop (`crate::copies`) runs on them for a place of
//! the user's own and for Backspin Cloud. Each rule stands here once.
//!
//! | Module | What it is |
//! |---|---|
//! | [`gates`] | the facts of the gates, gathered cheapest first |
//! | [`recorder`] | the recorder's word on games as the game gate needs it |
//! | [`line`](mod@line) | the route to the place and the samples of its interface, for the quiet line |
//! | [`jobs`] | the jobs on their worker threads: how many side by side, what a stop reaches |
//! | [`measure`] | when the speed test runs, and what becomes of its result |
//! | [`rates`] | the upload rate of each clip in flight, and a rate in words |
//! | [`overview`] | what the settings page shows of all of it, how far a run is (`stretch`) included |

pub mod gates;
pub mod jobs;
pub mod line;
pub mod measure;
pub mod overview;
pub mod rates;
pub mod recorder;

mod stretch;

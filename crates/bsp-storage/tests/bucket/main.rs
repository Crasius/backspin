//! The storage of a bucket, checked against stand-ins for its server on loopback: how it runs
//! beside a game and under the user's hand (`process`), what a clip's menu offers (`menu`) and what
//! the add-on's page can say of it (`overview`); and against a local S3 server, which is not
//! always there: the uploads and the streams end to end (`e2e`), beside a game (`game`), and the
//! speed test (`line_measure`).

#![expect(
    clippy::unwrap_used,
    clippy::unwrap_in_result,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod e2e;
mod game;
mod holding;
mod line_measure;
mod menu;
mod net;
mod overview;
mod process;
mod proxy;
mod rig;
mod silent;
mod taking;

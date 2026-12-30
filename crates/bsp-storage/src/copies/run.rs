//! What runs around the control thread: what [`serve`] starts, in this order.
//!
//! 1. The marker that one alone looks after this place (`bsp_ipc::storage_instance`): the program
//!    of a version from before the host may still run, and two never work on one journal.
//! 2. The place's own part ([`Parts`]).
//! 3. The storage's pipe for the app, served by the front (`super::front`). A pipe that does not
//!    start leaves the storage working without the app.
//! 4. The control thread's rounds on the calling thread (`super::control`), until the storage is
//!    ended ([`Post::stop`]).
//!
//! On the way out the control thread's jobs stop first, then the front's streams, the pipe and the
//! marker.

use std::io;
use std::sync::Arc;

use bsp_cloud::wait::Timing;
use bsp_ipc::{SingleInstance, StorageServer};
use bsp_model::addon::AddonId;
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use tracing::info;

use super::clip::Site;
use super::control::{Control, ControlSetup};
use super::front::{Facts, Front};
use super::mailbox::{Mail, Mailbox, Post};
use super::{Desk, Place, Shows};
use crate::export::InFront;
use crate::pacing::Pacing;
use crate::recorder::Heard;
use crate::uploads::recorder::GameLink;

/// What the loop runs on: the user's folders and pipes, or a test's.
pub struct Setup {
    /// The id clips know their copies by.
    pub id: AddonId,
    pub paths: AppPaths,
    pub library: Arc<Catalogue>,
    pub clock: Arc<dyn Clock>,
    /// The recorder's pipe, for its word on games.
    pub recorder_pipe: String,
    /// The storage's pipe for the app.
    pub app_pipe: String,
    /// What the data pipes are named by.
    pub data_pipes: String,
    /// The marker's name.
    pub instance: String,
    /// How the waits follow `clock` (`crate::pacing`): real time, or a test's clock it steps.
    pub pacing: Pacing,
}

/// How [`serve`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Stopped,
    /// Another program looks after this place; this one stepped aside.
    OtherInstance,
}

/// What a place builds its own part on.
pub struct Ground<M> {
    pub paths: AppPaths,
    pub clock: Arc<dyn Clock>,
    /// How the waits of the place's own work follow `clock`.
    pub timing: Timing,
    pub post: Post<M>,
}

/// A place's own part (`super`, module doc).
pub struct Parts<D> {
    pub desk: D,
    pub place: Arc<dyn Place>,
    pub shows: Arc<dyn Shows>,
}

/// Serves the storage of `setup` on the calling thread until it ends (module doc).
pub fn serve<D: Desk>(
    setup: Setup,
    build: impl FnOnce(Ground<D::Mail>) -> Parts<D>,
) -> io::Result<Ended> {
    let Setup { id, paths, library, clock, pacing, .. } = setup;
    let Some(marker) = SingleInstance::acquire(&setup.instance)? else {
        return Ok(Ended::OtherInstance);
    };
    info!("The storage of {id} starts.");
    let timing = pacing.timing();
    let (post, mailbox) = Mailbox::new(pacing);
    let in_front = Arc::<InFront>::default();
    let facts = Arc::new(Facts::new(Arc::clone(&in_front)));
    let Parts { mut desk, place, shows } = build(Ground {
        paths: paths.clone(),
        clock: Arc::clone(&clock),
        timing: timing.clone(),
        post: post.clone(),
    });
    let words = place.words().clone();
    let time = (Arc::clone(&clock), timing.clone());
    let site =
        Arc::new(Site::new((paths.clone(), Arc::clone(&library)), time, place, Arc::clone(&facts)));
    desk.begin(&site);
    let front = Arc::new(Front::new(site, setup.data_pipes, post.clone(), Arc::clone(&shows)));
    let serving = Arc::clone(&front);
    let on = move |client, heard| serving.hear(client, heard);
    let server = StorageServer::serve(&setup.app_pipe, on)
        .inspect_err(|error| {
            tracing::error!("The app cannot reach the storage of {id}: no pipe: {error}");
        })
        .ok();
    if let Some(server) = &server {
        front.connect(server.notices().clone());
    }
    let hears = post.clone();
    // On the thread of the pipe's reader: a game in front is known at once.
    let on = Arc::new(move |heard| {
        hears.send(match heard {
            Heard::State { state, running } => {
                in_front.heard(&running);
                Mail::Recorder(state)
            }
            Heard::Lost => {
                in_front.heard(&[]);
                Mail::RecorderLost
            }
        });
    });
    let recorder = GameLink::new(setup.recorder_pipe, on);
    Control::new(ControlSetup {
        paths,
        library,
        clock,
        timing,
        addon: id.clone(),
        words,
        desk,
        mailbox,
        post,
        recorder,
        notices: server.as_ref().map(|server| server.notices().clone()),
        facts,
        shows,
    })
    .run();
    front.close_all();
    drop(server);
    info!("The storage of {id} ended.");
    drop(marker);
    Ok(Ended::Stopped)
}

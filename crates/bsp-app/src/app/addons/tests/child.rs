//! The cross-process path: a real add-on program, this test binary started as a child.

use std::io::Read as _;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use bsp_addon::message::{FromAddon, ToAddon, Track};
use bsp_ipc::{AddonServer, addon_pipe_name};
use ui_player::{ClipSource, PlayerState};

use super::{Temp, copied, found, play, ready, standing_clock, switched_on, until};
use crate::app::addons::Addons;
use crate::app::addons::fake::{self, Serve};
use crate::app::addons::link::LinkState;
use crate::app::addons::platform::Ready;
use crate::app::walkthrough::clips::Clip;

/// The child's environment: the add-on id it serves and the clip it plays.
const CHILD_ID: &str = "BSP_TEST_ADDON_ID";
const CHILD_CLIP: &str = "BSP_TEST_ADDON_CLIP";

/// The cross-process path: the app's real dial starts the stand-in add-on (this test binary as a
/// child, no window), greets it, plays a clip from it and reads every byte of it across its data
/// pipes; killed, the add-on fails the open clip's player and the link reports it gone.
#[test]
fn a_real_addon_program_is_started_greeted_played_from_and_killed() {
    let temp = Temp::new("child");
    let entry = Clip::new(3).real().write(&temp.paths());
    let id = format!("test-addon-{}", std::process::id());
    let entry = copied(&entry, &id);
    let child: Arc<Mutex<Option<Child>>> = Arc::default();
    let started = Arc::clone(&child);
    let video = entry.video_path.clone();
    let start = Box::new(move |addon: &crate::app::addons::link::Addon| {
        let exe = std::env::current_exe()?;
        let spawned = Command::new(exe)
            .args([
                "--exact",
                "app::addons::tests::child::the_stand_in_addon",
                "--ignored",
                "--test-threads=1",
            ])
            .env(CHILD_ID, &addon.id)
            .env(CHILD_CLIP, &video)
            // Its end, which this process holds, ends the stand-in.
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        *started.lock().unwrap() = Some(spawned);
        Ok(())
    });
    let mut dial = crate::app::addons::dial::PipeDial::new(start);
    dial.start_wait = None;
    let mut addons = Addons::new(
        vec![found(&id, bsp_addon::CONTRACT)],
        Arc::new(dial),
        super::wake(),
        standing_clock(),
    );
    addons.follow(&switched_on(&id));
    ready(&addons, &id);
    let streamer = addons.streamer();

    let prepared = streamer.open(&entry).unwrap();
    let (player, state) = play(prepared.clip);
    assert_eq!(state, PlayerState::Ready);
    drop(player);
    prepared.stream.close();

    let whole = std::fs::read(&entry.video_path).unwrap();
    let prepared = streamer.open(&entry).unwrap();
    let ClipSource::Bytes { source, .. } = prepared.clip else { panic!("a stream reads bytes") };
    let mut read = vec![0; whole.len()];
    let mut at = 0;
    while at < read.len() {
        at += source.read_at(u64::try_from(at).unwrap(), &mut read[at..]).unwrap();
    }
    assert_eq!(read, whole, "every byte across the pipe");
    drop(source);
    prepared.stream.close();

    let open = streamer.open(&entry).unwrap();
    child.lock().unwrap().as_mut().unwrap().kill().unwrap();
    let link = Arc::clone(addons.link(&id).unwrap());
    until("the link to see the kill", || matches!(link.state(), LinkState::Gone(_)));
    let (_, state) = play(open.clip);
    assert!(matches!(state, PlayerState::Failed(_)), "{state:?}");
    let _reaped = child.lock().unwrap().as_mut().unwrap().wait();
}

/// The stand-in add-on: run only as the child of the test above (its environment names the id).
#[test]
#[ignore = "the child of a_real_addon_program_is_started_greeted_played_from_and_killed"]
fn the_stand_in_addon() {
    let Ok(id) = std::env::var(CHILD_ID) else { return };
    let clip: Arc<[u8]> = std::fs::read(std::env::var(CHILD_CLIP).unwrap()).unwrap().into();
    let sender: Arc<Mutex<Option<bsp_ipc::PipeSender<bsp_ipc::AddonPipe>>>> = Arc::default();
    let replies = Arc::clone(&sender);
    let manifest = fake::manifest(&id);
    let pipe = addon_pipe_name(&id).unwrap();
    let server = AddonServer::start(&pipe, move |client, message| {
        let reply = match message {
            ToAddon::Hello { .. } => FromAddon::Welcome {
                contract: bsp_addon::CONTRACT,
                manifest: Box::new(manifest.clone()),
            },
            ToAddon::OpenStream { stream, .. } => {
                let pipes = vec![fake::pipe_name("child-now"), fake::pipe_name("child-ahead")];
                for pipe in &pipes {
                    fake::serve_track(pipe, Arc::clone(&clip), Serve::Blocks);
                }
                let len = u64::try_from(clip.len()).unwrap();
                let track =
                    Track { len, identity: "\"etag\"".to_owned(), pipes, layout_pipe: None };
                FromAddon::Opened { stream, tracks: vec![track] }
            }
            _ => return,
        };
        if let Some(sender) = replies.lock().unwrap().as_ref() {
            sender.send(client, &reply).unwrap();
        }
    })
    .unwrap();
    *sender.lock().unwrap() = Some(server.notices().clone());
    // As the kit's `program::serve`, once the pipe is served.
    Ready::of(&pipe).unwrap().announce();
    // Serves until the parent kills it; one that died closed its end of the pipe.
    let _parent_gone = std::io::stdin().read(&mut [0; 1]);
    drop(server);
}

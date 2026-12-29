//! What an add-on asks of the studio, from its answer to a view to what lies in the data folders:
//! each test runs a module of a few lines that asks for one thing when its page is shown, and
//! writes a line to its log once that is done.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod support;

use std::path::PathBuf;

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::link::{About, FromHost, Who};
use backspin_contract::message::{FromAddon, Level, Ticket};
use backspin_contract::op::{Compose, MediaOp, Op, Part};
use backspin_contract::package::{Permission, Wish};
use backspin_contract::view::{Kind, Node, TextStyle};
use bsp_host::{Host, Seams, StudioWork};
use bsp_media::test_support::write_clip;
use bsp_model::clip::AudioTrackKind;
use bsp_store::library::{self, picture};
use bsp_wasm::Limits;
use support::module::{Module, page};
use support::{App, Place};

const DONE: &str = "It is done";
const CLIP: u128 = 0x0a1b_2c3d_4e5f_4a6b_8c7d_9e0f_1a2b_3c4d;

fn is_done(notice: FromHost) -> Option<()> {
    matches!(notice, FromHost::Log { text, .. } if text == DONE).then_some(())
}

/// A host whose add-on `maker` was just asked for its page, and so asks for `op`.
fn started(place: &Place, op: MediaOp) -> (Host, App) {
    let asks = vec![FromAddon::Do { ticket: Ticket(1), op: Op::Media(op) }];
    let says = vec![FromAddon::Log { level: Level::Info, text: DONE.to_owned() }];
    let wish = Wish { permission: Permission::MakeClips, reason: "It makes videos".to_owned() };
    let mut setup = page();
    setup.permissions.push(wish);
    let module = Module::new(setup.clone()).on("Show", "", asks).on("Done", "", says).made();
    place.package("maker", &module, Some(setup));
    // The recorder's program beside the host's, as cargo builds them.
    let host = PathBuf::from(env!("CARGO_BIN_EXE_backspin-host"));
    let media = Box::new(StudioWork::new(host.with_file_name("backspin-recorder.exe")));
    let seams = Seams { media, ..Seams::default() };
    let host = place.host(Limits::default(), seams);
    let app = place.app(Who::Tool);
    app.switch("maker", true);
    app.show(1, "maker", "page", About::None);
    (host, app)
}

#[test]
fn a_picture_an_add_on_draws_is_kept_for_it() {
    let place = Place::new("draws");
    let words = Kind::Text { text: "Best of today".to_owned(), style: TextStyle::Display };
    let view = Box::new(Node::from(words));
    let op = MediaOp::Draw { name: "cover".to_owned(), view, size: [640, 360] };
    let (_host, app) = started(&place, op);
    app.until(|notice| match notice {
        FromHost::PictureKept { addon, name } => {
            (addon == "maker" && name == "cover").then_some(())
        }
        _ => None,
    });
    app.until(is_done);
    let file = place.paths.kept_picture_file("maker", "cover");
    let picture = picture::decode(&std::fs::read(file).unwrap(), 640).unwrap();
    assert_eq!((picture.width, picture.height), (640, 360));
}

#[test]
#[ignore = "gpu: the export worker of `cargo build -p bsp-recorder`"]
fn a_video_an_add_on_makes_is_a_clip_of_the_library() {
    let place = Place::new("makes");
    place.clip(CLIP, include_str!("clip.json"), 0);
    let video = place.paths.clips_dir().join("cs2").join(format!("clip {CLIP}.mp4"));
    write_clip(&video, &[AudioTrackKind::Game], None);

    let part = Part { clip: ClipId(CLIP), from: Span(0), to: Span(1_000) };
    let compose = Compose { title: "Best".to_owned(), parts: vec![part], ..Compose::default() };
    let (_host, app) = started(&place, MediaOp::Compose(compose));
    // Everybody hears of the new clip, before the add-on goes on or after.
    let mut heard = Vec::new();
    app.until(|notice| match notice {
        FromHost::ClipsChanged(clips) => {
            heard.extend(clips);
            None
        }
        notice => is_done(notice),
    });
    let found = library::scan(&place.paths).entries;
    let made = found.iter().find(|entry| entry.id.as_u128() != CLIP).expect("a new clip");
    assert_eq!(made.sidecar.title.as_deref(), Some("Best"));
    assert_eq!(made.sidecar.duration.as_millis(), 1_000);
    let id = ClipId(made.id.as_u128());
    if !heard.contains(&id) {
        app.until(|notice| match notice {
            FromHost::ClipsChanged(clips) => clips.contains(&id).then_some(()),
            _ => None,
        });
    }
}

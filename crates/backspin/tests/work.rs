//! Long work: where its progress goes, how a sheet ends, and what is done to a clip's sound.
#![expect(
    clippy::unused_self,
    reason = "a method of an add-on takes `&self`, whether it needs it or not"
)]

use backspin::contract::op::{Compose, MediaOp, Op};
use backspin::contract::{decode, encode};
use backspin::prelude::*;
use backspin::test::{TestApp, clip};

#[derive(Default)]
struct Works {
    job: State<Option<jobs::Job>>,
}

struct Copying {
    clip: Clip,
    part: State<f32>,
}

impl Addon for Works {
    fn setup(app: &mut Setup<Self>) {
        app.clip_menu("Copy", Self::copy);
        app.clip_menu("Louder", Self::louder);
        app.clip_menu("Send", Self::send);
        app.clip_menu("Without my voice", Self::without_voice);
        app.command("Begin", Self::begin);
        app.may_reach("a.net", "to send the clip");
        app.may(Permission::SendClips, "to send the clip");
        app.may(Permission::Sound, "to make it louder");
        app.may(Permission::MakeClips, "to keep the louder copy");
    }
}

impl Works {
    fn begin(&self) {
        self.job.set(Some(jobs::start("Going on")));
    }

    fn copy(&self, clip: Clip) {
        sheet::open("Copying", Copying { clip, part: State::default() });
    }

    async fn send(&self, clip: Clip) -> Result {
        let copy = media::portable(&clip).await?;
        http::post("https://a.net/x").file("file", "clip.mp4", copy).await?;
        Ok(())
    }

    async fn without_voice(&self, clip: Clip) -> Result {
        let mut tracks = clip.tracks.clone();
        tracks.retain(|&track| track != Track::Microphone);
        media::compose("Without my voice").clip(&clip).tracks(&tracks).make().await?;
        media::compose("As it was").clip(&clip).make().await?;
        Ok(())
    }

    /// Answers one block late, as a filter does that looks ahead.
    async fn louder(&self, clip: Clip) -> Result {
        let voice = media::sound(&clip, Track::Microphone);
        if voice.is_silent().await? {
            bail!("Nothing is heard");
        }
        let mut before = vec![0.0; 480];
        let twice = move |block: &mut [f32]| {
            before.swap_with_slice(block);
            for sample in block {
                *sample *= 2.0;
            }
        };
        voice.blocks_of(480).comes_late(480).through(twice).into_copy("Louder").await?;
        Ok(())
    }
}

impl Component for Copying {
    fn view(&self) -> View {
        column(progress(self.part.get()))
    }

    async fn run(&self) -> Result {
        media::portable(&self.clip).progress(&self.part).await?;
        Ok(())
    }
}

impl Sheet for Copying {}

#[test]
fn a_sheet_whose_work_fails_closes_and_says_why() {
    let mut app = TestApp::<Works>::new();
    let own = app.clip(clip("cs2"));
    let is_copy = |op: &Op| matches!(op, Op::Media(MediaOp::Portable { .. }));
    app.refuses(is_copy, FaultKind::Failed, "No encoder is free");
    app.pick("Copy", [own]);
    assert_eq!(app.failed(), ["No encoder is free"]);
    assert!(!app.holds(|op| matches!(op, Op::Sheet { .. })));
}

/// Without it every copy an add-on ever made stayed on the drive until the add-on ended.
#[test]
fn a_copy_is_given_back_once_it_was_sent() {
    let mut app = TestApp::<Works>::new();
    let own = app.clip(clip("cs2"));
    app.answer_http(200, "");
    app.pick("Send", [own]);
    assert_eq!(app.failed(), [""; 0]);
    let [.., Op::Http(_), Op::Media(MediaOp::GiveBack { name })] = app.did() else {
        panic!("{:?}", app.did())
    };
    assert_eq!(name, "portable.mp4");
}

/// An empty list once meant every track, so the voice was in the video after all.
#[test]
fn a_video_keeps_exactly_the_tracks_that_were_named() {
    let mut app = TestApp::<Works>::new();
    let voice_only = app.clip(Clip { tracks: vec![Track::Microphone], ..clip("cs2") });
    app.pick("Without my voice", [voice_only]);
    app.assert_no_failure();
    let kept: Vec<_> = app.videos().iter().map(|video| video.tracks.clone()).collect();
    assert_eq!(kept, [Some(Vec::new()), None]);
    // The empty list has to be said on the way to the app too, or it is all of them again there.
    let sent = app.videos().into_iter().map(|video| decode::<Compose>(&encode(video)).unwrap());
    assert_eq!(sent.map(|video| video.tracks).collect::<Vec<_>>(), kept);
}

#[test]
fn a_silent_track_is_told_from_one_that_starts_late() {
    let mut app = TestApp::<Works>::new();
    let (silent, late) = (app.clip(clip("cs2")), app.clip(clip("cs2")));
    app.sound(silent, Track::Microphone, vec![0.0; 200_000]);
    let mut samples = vec![0.0; 200_000];
    samples[199_999] = 0.5;
    app.sound(late, Track::Microphone, samples);
    app.pick("Louder", [silent]);
    assert_eq!(app.failed(), ["Nothing is heard"]);
    app.pick("Louder", [late]);
    assert_eq!(app.failed().len(), 1);
}

/// Dropping the job said so to a runtime that was already gone, which aborted the process.
#[test]
fn an_add_on_can_end_while_it_holds_something() {
    let run = || {
        let mut app = TestApp::<Works>::new();
        app.pick("Begin", []);
        assert!(app.holds(|op| matches!(op, Op::Job { .. })));
    };
    assert!(std::thread::spawn(run).join().is_ok());
}

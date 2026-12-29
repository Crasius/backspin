//! Long work: where its progress goes, how a sheet ends, and what is done to a clip's sound.

use backspin::contract::op::{MediaOp, Op};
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
        app.command("Begin", Self::begin);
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

    /// Answers one block late, as a filter does that looks ahead.
    async fn louder(&self, clip: Clip) -> Result {
        let voice = media::sound(&clip, Track::Microphone);
        if voice.is_silent().await? {
            bail!("Nothing is heard");
        }
        let mut before = vec![0.0; 480];
        let twice = move |block: &mut [f32]| {
            before.swap_with_slice(block);
            block.iter_mut().for_each(|sample| *sample *= 2.0);
        };
        voice.blocks_of(480).comes_late(480).through(twice).into_copy("Louder").await?;
        Ok(())
    }
}

impl Sheet for Copying {
    fn view(&self) -> View {
        column(progress(self.part.get()))
    }

    async fn run(&self) -> Result {
        media::portable(&self.clip).progress(&self.part).await?;
        Ok(())
    }
}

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

#[test]
fn a_filter_that_answers_late_keeps_the_sound_in_its_place() {
    let mut app = TestApp::<Works>::new();
    let own = app.clip(clip("cs2"));
    // Longer than one stretch, and no whole number of blocks.
    let ramp: Vec<f32> =
        std::iter::successors(Some(0.0), |last| Some(last + 0.000_001)).take(100_001).collect();
    app.sound(own, Track::Microphone, ramp.clone());
    app.pick("Louder", [own]);

    assert_eq!(app.failed(), [""; 0]);
    let copy = app.titled("Louder");
    let heard = app.sound_of(copy, Track::Microphone);
    assert_eq!(heard.len(), ramp.len());
    assert!(heard.iter().zip(&ramp).all(|(heard, own)| *heard == own * 2.0));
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

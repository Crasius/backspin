//! The queue over every event (`super`): generated orders, notices and stamps, no process.

use std::path::PathBuf;

use bsp_ipc::{ExportFailure, ExportNotice, ExportStep, SoundAsk, VideoAsk};
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{Limit, Picture, Plan, PresetId, RateCap};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, ByteSize, FrameRate, FrameSize};

use super::{
    Effect, Event, Fault, Job, JobId, MEASURED, Made, Make, Order, Queue, Run, State, Told, Word,
};

pub fn at(millis: i64) -> Timestamp {
    Timestamp::from_hns(0) + TimeSpan::from_millis(millis)
}

/// An export of clip `clip` with the shipped Discord preset's values, its sound mixed.
pub fn order(clip: &str) -> Order {
    Order {
        clip: clip.to_owned(),
        source: PathBuf::from(format!(r"C:\Clips\{clip}.mp4")),
        stem: clip.to_owned(),
        folder: PathBuf::from(r"C:\Clips\Exports"),
        range: None,
        length: Some(TimeSpan::from_secs(48)),
        preset: PresetId::new("discord"),
        preset_name: "Discord".to_owned(),
        make: Some(Make {
            video: VideoAsk::Preset {
                codec: VideoCodec::H264,
                limit: Limit::megabytes(20),
                picture: Picture::AsItFits,
                frame_rate: RateCap::AsItFits,
            },
            sound: SoundAsk::Mix { bitrate: Bitrate::from_kbps(128), gains: Vec::new() },
            overlay: None,
            has_layers: false,
        }),
    }
}

pub fn plan() -> Plan {
    Plan {
        size: FrameSize::new(1280, 720),
        frame_rate: FrameRate::fps(60),
        video_bitrate: Bitrate::from_kbps(3_100),
        sound_bitrate: Bitrate::from_kbps(128),
        bytes: ByteSize::from_bytes(19_080_000),
    }
}

pub fn file(clip: &str) -> PathBuf {
    PathBuf::from(format!(r"C:\Clips\Exports\{clip} - Discord.mp4"))
}

pub fn progress(step: ExportStep, pass: u8, frames_done: u64, frames: u64) -> Told {
    Told::Notice(ExportNotice::Progress { step, pass, frames_done, frames })
}

pub fn done(megabytes: u64, secs: i64) -> Told {
    Told::Notice(ExportNotice::Done {
        frames: 2_880,
        duration: TimeSpan::from_secs(48),
        elapsed: TimeSpan::from_secs(secs),
        bytes: ByteSize::from_bytes(megabytes * 1_000_000),
        passes: 1,
    })
}

pub fn failed(reason: ExportFailure) -> Told {
    Told::Notice(ExportNotice::Failed { reason, detail: "the worker's own words".to_owned() })
}

/// A queue fed in order, every effect kept.
#[derive(Default)]
struct Fed {
    queue: Queue,
    effects: Vec<Effect>,
}

impl Fed {
    fn asked(clips: &[&str]) -> Self {
        let mut fed = Self::default();
        fed.step(Event::Add(clips.iter().map(|clip| order(clip)).collect()));
        fed
    }

    fn step(&mut self, event: Event) -> Vec<Effect> {
        self.step_at(0, event)
    }

    fn step_at(&mut self, millis: i64, event: Event) -> Vec<Effect> {
        let effects = self.queue.step(at(millis), event);
        self.effects.extend(effects.iter().cloned());
        effects
    }

    /// The job that runs.
    fn running(&self) -> JobId {
        let runs = |job: &&Job| matches!(job.state, State::Running(_));
        self.queue.jobs().iter().find(runs).expect("an export runs").id
    }

    fn run(&self) -> &Run {
        let run = self.queue.jobs().iter().find_map(|job| match &job.state {
            State::Running(run) => Some(run),
            _ => None,
        });
        run.expect("an export runs")
    }

    fn told(&mut self, told: Told) -> Vec<Effect> {
        let id = self.running();
        self.step(Event::Told(id, told))
    }

    /// The running export writes `megabytes` and its worker ends.
    fn finish(&mut self, megabytes: u64) -> Vec<Effect> {
        let clip = self.clip_of(self.running());
        self.told(Told::Named(file(&clip)));
        self.told(done(megabytes, 41));
        self.told(Told::Gone)
    }

    fn clip_of(&self, id: JobId) -> String {
        let job = self.queue.jobs().iter().find(|job| job.id == id).expect("the job");
        job.order.clip.clone()
    }

    /// The batch as clip and state, in order.
    fn states(&self) -> Vec<(&str, &'static str)> {
        let word = |state: &State| match state {
            State::Waiting => "waiting",
            State::Running(_) => "running",
            State::Done(_) => "done",
            State::Failed(_) => "failed",
        };
        self.queue.jobs().iter().map(|job| (job.order.clip.as_str(), word(&job.state))).collect()
    }

    fn starts(&self) -> Vec<&str> {
        let starts = self.effects.iter().filter_map(|effect| match effect {
            Effect::Start(_, order) => Some(order.clip.as_str()),
            _ => None,
        });
        starts.collect()
    }

    fn said(&self) -> Vec<Word> {
        let said = |effect: &Effect| match effect {
            Effect::Say(word) => Some(*word),
            _ => None,
        };
        self.effects.iter().filter_map(said).collect()
    }

    fn reveals(&self) -> Vec<Vec<PathBuf>> {
        let revealed = |effect: &Effect| match effect {
            Effect::Reveal(files) => Some(files.clone()),
            _ => None,
        };
        self.effects.iter().filter_map(revealed).collect()
    }
}

#[test]
fn exports_run_one_at_a_time_in_the_order_asked_and_the_next_starts_when_the_worker_is_gone() {
    let mut fed = Fed::asked(&["Ace", "Clutch", "Headshot"]);
    assert_eq!(fed.starts(), ["Ace"], "only the first starts");
    assert_eq!(fed.queue.pending(), 3);
    assert_eq!(fed.states(), [("Ace", "running"), ("Clutch", "waiting"), ("Headshot", "waiting")]);
    fed.told(Told::Named(file("Ace")));
    fed.told(Told::Notice(ExportNotice::Started { plan: plan(), frames: 2_880 }));
    fed.told(done(19, 41));
    // The worker told its result and still runs: the second waits for its end.
    assert_eq!(fed.starts(), ["Ace"], "two workers never run side by side");
    fed.told(Told::Gone);
    assert_eq!(fed.starts(), ["Ace", "Clutch"]);
    let made = Made {
        file: file("Ace"),
        plan: Some(plan()),
        bytes: ByteSize::from_bytes(19_000_000),
        elapsed: TimeSpan::from_secs(41),
    };
    assert_eq!(fed.queue.jobs()[0].state, State::Done(made));
    // An export asked for while the batch runs joins it.
    fed.step(Event::Add(vec![order("Late")]));
    assert_eq!(fed.queue.jobs().len(), 4);
    assert_eq!(fed.starts(), ["Ace", "Clutch"], "it waits its turn");
}

#[test]
fn a_failed_export_keeps_its_reason_and_does_not_stop_the_queue() {
    let mut fed = Fed::asked(&["Ace", "Clutch", "Headshot"]);
    fed.told(failed(ExportFailure::DiskFull));
    fed.told(Told::Gone);
    assert_eq!(fed.starts(), ["Ace", "Clutch"], "the next one starts");
    let disk_full = State::Failed(Fault::Worker(ExportFailure::DiskFull));
    assert_eq!(fed.queue.jobs()[0].state, disk_full);
    // The recorder's program did not start, and a worker that ends without a word crashed.
    fed.told(Told::NoWorker);
    fed.told(Told::Gone);
    fed.told(progress(ExportStep::Encoding, 1, 10, 90));
    fed.told(Told::Gone);
    let faults: Vec<&State> = fed.queue.jobs().iter().map(|job| &job.state).collect();
    let (no_worker, crashed) = (State::Failed(Fault::NoWorker), State::Failed(Fault::Crashed));
    assert_eq!(faults, [&disk_full, &no_worker, &crashed]);
    assert!(fed.queue.has_ended());
    assert_eq!(fed.reveals(), Vec::<Vec<PathBuf>>::new(), "nothing was made");
}

#[test]
fn an_ask_whose_preset_is_gone_fails_at_once_and_the_others_run() {
    let mut fed = Fed::default();
    let gone = Order { make: None, ..order("Ace") };
    fed.step(Event::Add(vec![gone, order("Clutch")]));
    assert_eq!(fed.states(), [("Ace", "failed"), ("Clutch", "running")]);
    assert_eq!(fed.queue.jobs()[0].state, State::Failed(Fault::NoPreset));
    assert_eq!(fed.starts(), ["Clutch"]);
}

#[test]
fn the_batchs_end_reveals_every_file_it_made_once_and_the_next_ask_starts_a_new_batch() {
    let mut fed = Fed::asked(&["Ace", "Clutch"]);
    fed.finish(19);
    assert_eq!(fed.reveals(), Vec::<Vec<PathBuf>>::new(), "one still runs");
    let effects = fed.finish(18);
    assert_eq!(effects, [Effect::Reveal(vec![file("Ace"), file("Clutch")])]);
    assert!(fed.queue.has_ended());
    assert_eq!(fed.states(), [("Ace", "done"), ("Clutch", "done")], "the card keeps the batch");
    assert!(!fed.queue.reveal_waits());
    // The user looks at the queue and closes nothing: no second window.
    fed.step(Event::Toggle);
    fed.step(Event::Front(None));
    assert_eq!(fed.reveals().len(), 1);
    // A new ask replaces the ended batch; its end shows only its own file.
    fed.step(Event::Add(vec![order("Headshot")]));
    assert_eq!(fed.states(), [("Headshot", "running")]);
    assert!(!fed.queue.is_open(), "a new batch's queue is closed");
    fed.finish(17);
    assert_eq!(fed.reveals().last(), Some(&vec![file("Headshot")]));
    fed.step(Event::Close);
    assert_eq!(fed.states(), [], "the X closes an ended batch's card");
}

#[test]
fn the_x_does_not_close_a_batch_that_still_runs() {
    let mut fed = Fed::asked(&["Ace"]);
    fed.step(Event::Close);
    assert_eq!(fed.states(), [("Ace", "running")]);
    fed.step(Event::Retry);
    assert_eq!(fed.starts(), ["Ace"], "nothing to try again while it runs");
}

#[test]
fn a_game_in_front_pauses_the_running_export_starts_none_and_holds_the_window_back() {
    let mut fed = Fed::asked(&["Ace", "Clutch"]);
    assert_eq!(fed.step(Event::Front(Some("THE FINALS".to_owned()))), [Effect::Say(Word::Pause)]);
    assert!(fed.run().is_paused);
    assert_eq!(fed.queue.front(), Some("THE FINALS"));
    // Another game takes the front from the first: nothing new for the worker.
    assert_eq!(fed.step(Event::Front(Some("Counter-Strike 2".to_owned()))), []);
    assert_eq!(fed.queue.front(), Some("Counter-Strike 2"));
    // It was writing its file, which a pause does not hold: it ends while the game is in front.
    fed.finish(19);
    assert_eq!(fed.starts(), ["Ace"], "the next one waits for the game");
    assert_eq!(fed.states(), [("Ace", "done"), ("Clutch", "waiting")]);
    assert_eq!(fed.step(Event::Front(None)).len(), 1, "the game left: it starts");
    assert_eq!(fed.starts(), ["Ace", "Clutch"]);
    // The game comes back, goes, comes back: each change reaches the worker once.
    fed.step(Event::Front(Some("THE FINALS".to_owned())));
    fed.step(Event::Front(None));
    fed.step(Event::Front(Some("THE FINALS".to_owned())));
    assert_eq!(fed.said(), [Word::Pause, Word::Pause, Word::Resume, Word::Pause]);
    // The batch ends while the game is in front: its window waits until the game leaves.
    fed.finish(18);
    assert!(fed.queue.has_ended());
    assert_eq!(fed.reveals(), Vec::<Vec<PathBuf>>::new(), "never over a game");
    assert!(fed.queue.reveal_waits());
    let effects = fed.step(Event::Front(None));
    assert_eq!(effects, [Effect::Reveal(vec![file("Ace"), file("Clutch")])]);
    assert!(!fed.queue.reveal_waits());
}

#[test]
fn an_ask_while_a_game_is_in_front_waits_and_its_x_drops_it() {
    let mut fed = Fed::default();
    fed.step(Event::Front(Some("THE FINALS".to_owned())));
    fed.step(Event::Add(vec![order("Ace"), order("Clutch")]));
    assert_eq!(fed.starts(), Vec::<&str>::new());
    assert_eq!(fed.queue.pending(), 2);
    assert_eq!(fed.step(Event::Cancel), [], "no worker to tell");
    assert_eq!(fed.states(), [("Clutch", "waiting")]);
    fed.step(Event::Front(None));
    assert_eq!(fed.starts(), ["Clutch"]);
}

#[test]
fn cancel_ends_the_running_export_which_leaves_the_batch_when_its_worker_is_gone() {
    let mut fed = Fed::asked(&["Ace", "Clutch"]);
    assert_eq!(fed.step(Event::Cancel), [Effect::Say(Word::Cancel)]);
    assert!(fed.run().is_cancelled);
    assert_eq!(fed.step(Event::Cancel), [], "said once");
    assert_eq!(fed.step(Event::Front(Some("THE FINALS".to_owned()))), [], "no pause for it");
    fed.step(Event::Front(None));
    assert_eq!(fed.starts(), ["Ace"], "its worker still ends");
    fed.told(failed(ExportFailure::Cancelled));
    fed.told(Told::Gone);
    assert_eq!(fed.states(), [("Clutch", "running")], "it left, the next one runs");
    // A worker killed without a word after the cancel leaves the same way.
    fed.step(Event::Cancel);
    fed.told(Told::Gone);
    assert_eq!(fed.states(), [], "it left too");
    assert_eq!(fed.reveals(), Vec::<Vec<PathBuf>>::new());
}

#[test]
fn an_export_that_was_written_before_the_cancel_reached_it_counts() {
    let mut fed = Fed::asked(&["Ace"]);
    fed.told(Told::Named(file("Ace")));
    fed.told(done(19, 41));
    assert_eq!(fed.step(Event::Cancel), [], "it told its result: nothing to cancel");
    assert_eq!(fed.told(Told::Gone), [Effect::Reveal(vec![file("Ace")])]);
    // The cancel was on its way as the worker wrote its last notice.
    let mut raced = Fed::asked(&["Clutch"]);
    raced.told(Told::Named(file("Clutch")));
    raced.step(Event::Cancel);
    raced.told(done(18, 30));
    raced.told(Told::Gone);
    assert_eq!(raced.states(), [("Clutch", "done")], "the file is there");
}

#[test]
fn cancel_all_drops_what_waits_keeps_what_was_made_and_opens_no_window() {
    let mut fed = Fed::asked(&["Ace", "Clutch", "Headshot"]);
    fed.finish(19);
    assert_eq!(fed.step(Event::CancelAll), [Effect::Say(Word::Cancel)]);
    assert_eq!(fed.states(), [("Ace", "done"), ("Clutch", "running")], "the waiting one is gone");
    fed.told(Told::Gone);
    assert_eq!(fed.states(), [("Ace", "done")]);
    assert!(fed.queue.has_ended());
    assert_eq!(fed.reveals(), Vec::<Vec<PathBuf>>::new(), "the user stopped the batch");
    assert!(!fed.queue.reveal_waits());
    // Exports asked for after a Cancel all whose worker still ends are worth their window.
    let mut again = Fed::asked(&["Ace", "Clutch"]);
    again.step(Event::CancelAll);
    again.step(Event::Add(vec![order("Headshot")]));
    again.told(Told::Gone);
    again.finish(17);
    assert_eq!(again.reveals(), [vec![file("Headshot")]]);
}

#[test]
fn try_again_asks_for_the_failed_exports_that_may_work_now_as_a_new_batch() {
    let mut fed = Fed::asked(&["Ace", "Clutch", "Headshot"]);
    fed.finish(19);
    fed.told(failed(ExportFailure::DiskFull));
    fed.told(Told::Gone);
    fed.told(failed(ExportFailure::TooLong));
    fed.told(Told::Gone);
    assert_eq!(fed.states(), [("Ace", "done"), ("Clutch", "failed"), ("Headshot", "failed")]);
    fed.step(Event::Retry);
    // A part too long for its size stays too long: only the full drive is tried again.
    assert_eq!(fed.states(), [("Clutch", "running")]);
    assert_eq!(fed.starts(), ["Ace", "Clutch", "Headshot", "Clutch"]);
}

#[test]
fn what_an_old_worker_tells_changes_no_other_job() {
    let mut fed = Fed::asked(&["Ace", "Clutch"]);
    let first = fed.running();
    fed.told(Told::Gone);
    let before = fed.queue.clone();
    for told in [done(19, 41), Told::Named(file("Ace")), Told::Gone] {
        assert_eq!(fed.step(Event::Told(first, told)), []);
    }
    assert_eq!(fed.queue, before, "the first job's worker is gone: its words are stale");
}

#[test]
fn the_bar_counts_the_sound_first_then_the_frames_and_is_never_full_before_the_end() {
    let mut fed = Fed::asked(&["Ace"]);
    let fraction = |fed: &Fed, mixes| fed.run().fraction(mixes);
    assert!(fraction(&fed, true).abs() < f32::EPSILON, "nothing told yet");
    fed.told(progress(ExportStep::Reading, 1, 1_440, 2_880));
    assert!((fraction(&fed, true) - 0.025).abs() < 1e-6, "half of the sound's share");
    fed.told(progress(ExportStep::Encoding, 1, 0, 2_880));
    assert!((fraction(&fed, true) - 0.05).abs() < 1e-6, "the frames start after the sound");
    assert!(fraction(&fed, false).abs() < f32::EPSILON, "copied sound takes no share");
    fed.told(progress(ExportStep::Encoding, 1, 2_880, 2_880));
    assert!((fraction(&fed, true) - 0.99).abs() < 1e-6);
    // A second pass encodes everything again: the bar goes back with it.
    fed.told(progress(ExportStep::Encoding, 2, 720, 2_880));
    assert!((fraction(&fed, false) - 0.2475).abs() < 1e-6);
    fed.told(progress(ExportStep::Writing, 2, 0, 2_880));
    assert!((fraction(&fed, true) - 0.99).abs() < 1e-6, "never full before the end");
}

/// Feeds an encode pass at 60 frames a second, five notices a second, from `from_ms` on; the
/// time left after each notice.
fn encode(fed: &mut Fed, pass: u8, from_ms: i64, notices: i64) -> Vec<Option<TimeSpan>> {
    let id = fed.running();
    let mut left = Vec::new();
    for notice in 0..=notices {
        let frames_done = u64::try_from(notice * 12).unwrap();
        let told = progress(ExportStep::Encoding, pass, frames_done, 2_880);
        fed.step_at(from_ms + notice * 200, Event::Told(id, told));
        left.push(fed.run().left);
    }
    left
}

#[test]
fn the_time_left_follows_the_pace_of_the_pass_once_it_was_measured() {
    let mut fed = Fed::asked(&["Ace"]);
    fed.told(progress(ExportStep::Reading, 1, 2_880, 2_880));
    assert_eq!(fed.run().left, None, "reading the sound tells no time");
    // 2,880 frames at 60 a second: 48 s in all.
    let left = encode(&mut fed, 1, 1_000, 50);
    let measured = usize::try_from(MEASURED.as_millis() / 200).unwrap();
    assert!(left[..measured].iter().all(Option::is_none), "nothing before {MEASURED} passed");
    assert_eq!(left[measured], Some(TimeSpan::from_secs(46)), "2 s of 48 s done");
    assert_eq!(left[50], Some(TimeSpan::from_secs(38)), "10 s of 48 s done");
}

#[test]
fn a_pause_and_a_second_pass_start_the_measure_of_the_time_left_again() {
    let mut fed = Fed::asked(&["Ace"]);
    encode(&mut fed, 1, 0, 50);
    assert_eq!(fed.run().left, Some(TimeSpan::from_secs(38)));
    // A game is in front for a minute: the wait is no pace.
    fed.step_at(10_000, Event::Front(Some("THE FINALS".to_owned())));
    assert_eq!(fed.run().left, None, "nothing is told while it waits");
    fed.step_at(70_000, Event::Front(None));
    let id = fed.running();
    let told = |fed: &mut Fed, millis, frames_done| {
        let told = progress(ExportStep::Encoding, 1, frames_done, 2_880);
        fed.step_at(millis, Event::Told(id, told));
        fed.run().left
    };
    assert_eq!(told(&mut fed, 70_000, 600), None, "measured anew from here");
    assert_eq!(told(&mut fed, 73_000, 780), Some(TimeSpan::from_secs(35)), "60 a second again");
    // The first pass came out too large: the second starts at its first frame.
    let left = encode(&mut fed, 2, 100_000, 15);
    assert_eq!(left[0], None);
    assert_eq!(left[15], Some(TimeSpan::from_secs(45)), "3 s of the second pass's 48 s");
    // Half the pace: a slower pass says so.
    let mut slow = Fed::asked(&["Clutch"]);
    let id = slow.running();
    for (millis, frames_done) in [(0, 0), (4_000, 120)] {
        let told = progress(ExportStep::Encoding, 1, frames_done, 2_880);
        slow.step_at(millis, Event::Told(id, told));
    }
    assert_eq!(slow.run().left, Some(TimeSpan::from_secs(92)), "30 a second for 2,760 frames");
}

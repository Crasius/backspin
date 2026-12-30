//! Clips that wait for their last moment, through the real control and disk paths on the detector
//! tests' harness, whose streams answer when the test says so (`Live::answer_by_hand`).

use bsp_model::clip::Sidecar;
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameRate;

use super::{DISK_JOBS, WAIT, save_manual, t};
use crate::clips::timeline::tests::video_spec;
use crate::control::detect_tests::{Harness, at, settings};
use crate::control::effects;
use crate::control::session::Input;
use crate::ring::order::{Answer, Loss};

/// A minute of the buffer, whose streams answer by hand.
fn waiting(name: &str) -> Harness {
    let mut harness = Harness::session(name, "the-finals", settings());
    harness.stream();
    harness.run_to(at(60));
    harness.control.holder_run_mut().live.as_mut().unwrap().answer_by_hand();
    harness
}

/// A manual clip of the last `secs` at a minute, or why not.
fn save(harness: &mut Harness, secs: i64) -> Result<(), String> {
    save_manual(&mut harness.control, Some(TimeSpan::from_secs(secs)), at(60))
}

/// The two streams' answers to the oldest clip that nobody took them of.
fn asked(harness: &Harness) -> [Answer; 2] {
    let answers = harness.control.holder_run().live.as_ref().unwrap().asked();
    answers.try_into().ok().expect("a picture's and the sound's")
}

/// Nothing of the clip is missing.
fn answer_all(answers: [Answer; 2]) {
    for answer in answers {
        answer.through(None);
    }
}

fn seconds(clips: &[Sidecar]) -> Vec<i64> {
    let length = |clip: &Sidecar| (clip.duration.as_millis() + 500) / 1000;
    clips.iter().map(length).collect()
}

/// Regression: the control thread stood in the cut until every stream had answered, up to 3 s, and
/// with it everything else it does.
#[test]
fn a_clip_whose_last_moment_is_on_its_way_holds_up_nothing() {
    let mut harness = waiting("cut-waits");
    save(&mut harness, 10).unwrap();
    let [picture, sound] = asked(&harness);
    // The control thread goes on: a second of ticks, and one stream's answer.
    harness.run_to(at(61));
    picture.through(None);
    harness.settle();
    assert_eq!(harness.saved_files().len(), 0, "the sound is still on its way");
    sound.through(None);
    assert_eq!(seconds(&harness.manual_clips(1)), [10]);
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// Regression: a stream that lost the clip's last moment, or was gone, was a line in the log; one
/// that did not answer kept the clip from being cut at all.
#[test]
fn a_clip_without_its_last_moment_is_saved_and_says_what_it_lacks() {
    for loss in [Loss::Failed(1), Loss::Silent(2), Loss::Gone, Loss::Late] {
        let mut harness = waiting("cut-lacks");
        save(&mut harness, 10).unwrap();
        let [picture, sound] = asked(&harness);
        picture.through(None);
        let _late = match loss {
            Loss::Failed(_) | Loss::Silent(_) => {
                sound.through(Some(loss));
                None
            }
            Loss::Gone => {
                drop(sound);
                None
            }
            Loss::Late => {
                harness.run_to(at(60) + WAIT - TimeSpan::from_millis(250));
                assert_eq!(harness.saved_files().len(), 0, "it has until its deadline");
                harness.run_to(at(60) + WAIT);
                Some(sound)
            }
        };
        harness.settle();
        assert_eq!(seconds(&harness.manual_clips(1)), [10], "{loss:?}");
        let told = t!("clip.end_missing", reason = loss.reason());
        let failures = harness.failures();
        assert_eq!(failures.iter().map(|(_, reason)| reason).collect::<Vec<_>>(), [&told]);
        harness.end();
    }
}

#[test]
fn clips_are_cut_in_the_order_they_were_asked_for() {
    let mut harness = waiting("cut-order");
    save(&mut harness, 10).unwrap();
    save(&mut harness, 20).unwrap();
    let (first, second) = (asked(&harness), asked(&harness));
    answer_all(second);
    harness.settle();
    assert_eq!(harness.saved_files().len(), 0, "the second waits behind the first");
    answer_all(first);
    assert_eq!(seconds(&harness.manual_clips(2)), [10, 20]);
    harness.end();
}

#[test]
fn a_clip_too_many_is_refused_at_once() {
    let mut harness = waiting("cut-many");
    for _ in 0..DISK_JOBS {
        save(&mut harness, 10).unwrap();
    }
    assert_eq!(save(&mut harness, 10), Err(t!("clip.waiting").to_owned()));
    for _ in 0..DISK_JOBS {
        answer_all(asked(&harness));
    }
    assert_eq!(harness.manual_clips(DISK_JOBS).len(), DISK_JOBS);
    harness.end();
}

/// Regression: a larger picture or another format that came while the clip waited started the ring
/// over, and the clip was cut from what the new one held.
#[test]
fn a_clip_that_waits_keeps_the_generation_it_was_asked_in() {
    let mut harness = waiting("cut-generation");
    save(&mut harness, 10).unwrap();
    let live = harness.control.holder_run().live.as_ref().unwrap();
    live.ring().start_over(live.specs(), video_spec(30));
    harness.run_to(at(62));
    answer_all(asked(&harness));
    let clips = harness.manual_clips(1);
    assert_eq!(seconds(&clips), [10]);
    assert_eq!(clips[0].video.frame_rate, FrameRate::fps(60));
    // The next one is the new generation's.
    let now = at(62);
    save_manual(&mut harness.control, Some(TimeSpan::from_secs(10)), now).unwrap();
    answer_all(asked(&harness));
    let clips = harness.manual_clips(2);
    assert_eq!(clips[1].video.frame_rate, FrameRate::fps(30));
    harness.end();
}

/// The buffer is switched off while a clip waits: its stages end with everything they hold, and the
/// clip is cut before the ring goes.
#[test]
fn a_buffer_that_ends_leaves_its_waiting_clip_behind_it() {
    let mut harness = waiting("cut-buffer-off");
    save(&mut harness, 10).unwrap();
    let answers = asked(&harness);
    effects::apply_input(&mut harness.control, 0, Input::ToggleBuffer, "test").unwrap();
    assert!(harness.control.runs[0].live.is_none(), "the buffer is off");
    answer_all(answers);
    assert_eq!(seconds(&harness.manual_clips(1)), [10]);
    assert_eq!(harness.failures(), []);
    harness.end();
}

//! What add-ons say and want, on the control thread: the facts in the clips they were true at, the
//! moments, and who a recording belongs to (module doc of `addons`).

use std::sync::Mutex;

use backspin_contract::clip::Span;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::control::PipelineCommand;
use bsp_model::settings::Settings;

use super::super::detect_tests::{Harness, KILL, at, detected, settings};
use super::*;
use crate::control::Scope;
use crate::test_kinds::declared;

const ADDON: &str = "the-finals";

/// What the host was told.
#[derive(Clone, Default)]
struct Told(Arc<Mutex<Vec<ToHost>>>);

impl Told {
    fn take(&self) -> Vec<ToHost> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

fn harness(name: &str, game: &str, settings: Settings) -> (Harness, Told) {
    let mut harness = Harness::new(name, game, settings);
    let told = Told::default();
    let to = told.clone();
    let tell = move |said| to.0.lock().unwrap().push(said);
    harness.control.addons = Addons::new(Arc::new(tell));
    (harness, told)
}

fn says(harness: &mut Harness, addon: &str, ops: Vec<RecorderOp>) {
    let now = harness.control.clock.now();
    heard(&mut harness.control, FromHost::Step { addon: addon.to_owned(), ops }, now);
}

fn score(value: &str) -> RecorderOp {
    RecorderOp::Now { name: "score".to_owned(), value: Blob(value.as_bytes().to_vec()) }
}

fn score_of(clip: &Sidecar) -> String {
    let bytes = STANDARD.decode(&clip.ext["the-finals/score"]).unwrap();
    String::from_utf8(bytes).unwrap()
}

/// A kill at 5/2/3 says 5/2/3 although the clip is cut after the score went on, and a manual clip
/// says what was true at the key.
#[test]
fn a_clip_says_the_score_it_was_made_at() {
    let (mut harness, _) = harness("addon-facts", ADDON, settings());
    let game = GameId::new(ADDON);
    harness.run_to(at(20));
    says(&mut harness, ADDON, vec![score("4/2/3")]);
    harness.control.handle(detected(&game, declared(ADDON, KILL), 20));
    harness.run_to(at(24));
    says(&mut harness, ADDON, vec![score("5/2/3")]);
    harness.control.handle(detected(&game, declared(ADDON, KILL), 24));
    let pressed = harness.control.clock.now();
    harness.run_to(at(26));
    says(&mut harness, ADDON, vec![score("5/3/3")]);
    clips::save_manual(&mut harness.control, None, pressed).unwrap();
    harness.run_to(at(120));
    assert_eq!(score_of(&harness.clips(ClipKind::Manual, 1)[0]), "5/2/3", "at the key");
    assert_eq!(score_of(&harness.auto_clips(1)[0]), "5/2/3", "at the last kill");
    harness.end();
}

/// The moments of an add-on are the game's events: they make the clip its rules ask for, with the
/// facts of the same step; one its game does not declare is none.
#[test]
fn moments_of_an_add_on_make_clips_as_the_games_own_sources_do() {
    let (mut harness, _) = harness("addon-moments", ADDON, settings());
    for second in [20, 24] {
        harness.run_to(at(second));
        let at = time(harness.control.clock.wall_now());
        let happened = |kind: &str| Happened { kind: kind.to_owned(), at, value: 0.0 };
        let moments = RecorderOp::Moments(vec![happened(KILL), happened("not-declared")]);
        // The order within a step does not matter: it is one.
        says(&mut harness, ADDON, vec![moments, score(&second.to_string())]);
    }
    harness.run_to(at(120));
    let clip = harness.auto_clips(1).remove(0);
    assert_eq!(clip.markers.len(), 2, "{:?}", clip.markers);
    assert_eq!(score_of(&clip), "24");
    harness.end();
}

fn order(harness: &mut Harness, order: &str, op: RecorderOp) {
    let (order, addon) = (order.to_owned(), "record-matches".to_owned());
    let now = harness.control.clock.now();
    heard(&mut harness.control, FromHost::Order { order, addon, op }, now);
}

fn record(harness: &mut Harness, name: &str) {
    order(harness, name, RecorderOp::Record { title: "Ranked".to_owned() });
}

fn release(harness: &mut Harness, order: &str) {
    let now = harness.control.clock.now();
    heard(&mut harness.control, FromHost::Release(order.to_owned()), now);
}

fn toggles(harness: &mut Harness, sees_it: bool) {
    let at = harness.control.clock.now();
    harness.control.command(&PipelineCommand::ToggleRecording { at, sees_it });
}

fn is_recording(harness: &Harness) -> bool {
    harness.control.recording.is_some()
}

/// How the orders ended, by name: well, or with which fault.
fn ends(told: &Told) -> Vec<(String, Option<FaultKind>)> {
    let ended = |said| match said {
        ToHost::Ended { order, result } => Some((order, result.err().map(|fault| fault.kind))),
        ToHost::Began(order) => Some((format!("{order} began"), None)),
        _ => None,
    };
    told.take().into_iter().filter_map(ended).collect()
}

fn ended(name: &str, fault: Option<FaultKind>) -> (String, Option<FaultKind>) {
    (name.to_owned(), fault)
}

#[test]
fn a_recording_of_an_add_on_ends_with_its_own_order_only() {
    let (mut harness, told) = harness("addon-lease", ADDON, settings());
    harness.run_to(at(10));
    record(&mut harness, "one");
    assert!(is_recording(&harness));
    assert_eq!(ends(&told), [ended("one began", None)]);
    record(&mut harness, "two");
    assert_eq!(ends(&told), [ended("two", Some(FaultKind::Busy))], "refused at once");
    release(&mut harness, "two");
    assert!(is_recording(&harness), "another order ends nothing");
    release(&mut harness, "one");
    assert!(!is_recording(&harness));
    assert_eq!(ends(&told), [], "whoever released it knows");

    // The user's recording is nobody else's.
    toggles(&mut harness, false);
    record(&mut harness, "three");
    release(&mut harness, "three");
    assert!(is_recording(&harness));
    assert_eq!(ends(&told), [ended("three", Some(FaultKind::Busy))]);
    harness.end();
}

/// The key means "record this": nothing is lost, the recording is the user's from then on.
#[test]
fn the_key_makes_the_recording_of_an_add_on_the_users() {
    let (mut harness, told) = harness("addon-taken-over", ADDON, settings());
    harness.run_to(at(10));
    record(&mut harness, "one");
    told.take();
    let number = harness.control.recording.as_ref().map(|(number, _)| *number);
    toggles(&mut harness, false);
    assert_eq!(harness.control.recording.as_ref().map(|(number, _)| *number), number, "no gap");
    assert_eq!(ends(&told), [ended("one", Some(FaultKind::Declined))]);
    release(&mut harness, "one");
    assert!(is_recording(&harness), "its end does nothing any more");
    toggles(&mut harness, false);
    assert!(!is_recording(&harness), "the next press ends the user's own");
    harness.end();
}

/// Whoever saw that something is recorded and switched it off does not want it back until the next
/// match or run.
#[test]
fn a_recording_the_user_stopped_does_not_come_back_before_the_next_match() {
    let (mut harness, told) = harness("addon-stopped", ADDON, settings());
    harness.run_to(at(10));
    record(&mut harness, "one");
    toggles(&mut harness, true);
    assert!(!is_recording(&harness));
    record(&mut harness, "two");
    let refused =
        [ended("one began", None), ended("one", None), ended("two", Some(FaultKind::Declined))];
    assert_eq!(ends(&told), refused);

    harness.control.addons.opened();
    record(&mut harness, "three");
    assert_eq!(ends(&told), [ended("three began", None)]);
    assert!(is_recording(&harness));
    harness.end();
}

/// An add-on that stops, or the host with all of them, ends its recording and what it said.
#[test]
fn an_add_on_that_stops_takes_its_recording_and_its_facts_along() {
    let (mut harness, told) = harness("addon-silent", ADDON, settings());
    harness.run_to(at(10));
    says(&mut harness, ADDON, vec![score("1/0/0")]);
    record(&mut harness, "one");
    let silent = |harness: &mut Harness, addon: &str| {
        let now = harness.control.clock.now();
        heard(&mut harness.control, FromHost::Silent(addon.to_owned()), now);
    };
    let game = GameId::new(ADDON);
    silent(&mut harness, "somebody-else");
    assert!(is_recording(&harness));
    silent(&mut harness, "record-matches");
    assert!(!is_recording(&harness));
    assert_eq!(harness.control.known.now(&game).len(), 1, "the game's add-on still speaks");
    silent(&mut harness, "");
    assert!(harness.control.known.now(&game).is_empty());
    assert_eq!(ends(&told), [ended("one began", None)]);
    harness.end();
}

/// The game's end ends the order as well, and the recorder says so.
#[test]
fn the_end_of_the_game_ends_the_order() {
    let (mut harness, told) = harness("addon-game-over", ADDON, settings());
    harness.run_to(at(10));
    follow_games(&mut harness.control);
    follow_games(&mut harness.control);
    let running = told.take();
    let [ToHost::Running(runs)] = running.as_slice() else { panic!("{running:?}") };
    let names: Vec<_> = runs.iter().map(|run| (&*run.game, &*run.game_name)).collect();
    assert_eq!(names, [(ADDON, "THE FINALS")]);
    record(&mut harness, "one");
    effects::end_runs(&mut harness.control);
    follow_games(&mut harness.control);
    let said = told.take();
    assert!(said.contains(&ToHost::Running(Vec::new())), "{said:?}");
    let over =
        |said: &ToHost| matches!(said, ToHost::Ended { order, result: Ok(_) } if order == "one");
    assert!(said.iter().any(over), "{said:?}");
    record(&mut harness, "two");
    assert_eq!(ends(&told), [ended("two", Some(FaultKind::Missing))], "no game runs");
    harness.end();
}

/// A game the user switches away from still runs: the host hears that the other one is in front, and
/// of an end only when the game is gone.
#[test]
fn a_game_that_only_lost_the_front_has_not_ended() {
    let mut harness = Harness::with_runs("addon-two-games", Scope::default(), settings());
    let told = Told::default();
    let to = told.clone();
    harness.control.addons = Addons::new(Arc::new(move |said| to.0.lock().unwrap().push(said)));
    let running = |harness: &mut Harness| {
        follow_games(&mut harness.control);
        let games = |said| match said {
            ToHost::Running(runs) => Some(runs.into_iter().map(|run| run.game).collect::<Vec<_>>()),
            _ => None,
        };
        told.take().into_iter().filter_map(games).collect::<Vec<_>>()
    };
    let (finals, cs2) = (GameId::new(ADDON), GameId::new("cs2"));
    harness.focus(Some(&finals));
    harness.see(&finals, 1);
    harness.run_to(at(5));
    assert_eq!(running(&mut harness), [[ADDON]]);
    harness.focus(Some(&cs2));
    harness.see(&cs2, 2);
    harness.run_to(at(10));
    assert_eq!(running(&mut harness), [["cs2", ADDON]]);
    harness.gone(&finals);
    assert_eq!(running(&mut harness), [["cs2"]]);
    harness.end();
}

/// An add-on saves the clip of the key, as long as it asked for.
#[test]
fn an_add_on_saves_a_clip_of_its_length() {
    let (mut harness, told) = harness("addon-clip", ADDON, settings());
    harness.run_to(at(60));
    order(&mut harness, "clip", RecorderOp::SaveClip { length: Some(Span(10_000)) });
    assert_eq!(ends(&told), [ended("clip", None)]);
    let clip = harness.clips(ClipKind::Manual, 1).remove(0);
    assert!((9..=12).contains(&clip.duration.as_millis().div_euclid(1000)), "{}", clip.duration);
    let saved = told.take();
    assert!(matches!(saved.as_slice(), [ToHost::Saved(path)] if path.ends_with(".mp4")));
    harness.end();
}

/// The door never waits: what does not fit is refused, and what is there is taken in its order.
#[test]
fn the_door_keeps_the_order_and_its_bound() {
    let (mut harness, told) = harness("addon-door", ADDON, settings());
    let door = AddonDoor {
        shared: Arc::clone(&harness.control.shared),
        sender: harness.control.sender.clone(),
        clock: harness.control.clock.clone(),
        tell: Arc::clone(&harness.control.addons.tell),
    };
    record(&mut harness, "one");
    told.take();
    for number in 0..MOST_WAITING {
        let ops = vec![score(&number.to_string())];
        door.say(FromHost::Step { addon: ADDON.to_owned(), ops });
    }
    let (order, addon) = ("late".to_owned(), ADDON.to_owned());
    door.say(FromHost::Order { order, addon, op: RecorderOp::SaveClip { length: None } });
    assert_eq!(ends(&told), [ended("late", Some(FaultKind::Busy))]);
    for _ in 0..3 {
        door.say(FromHost::Release("one".to_owned()));
    }
    let waiting = harness.control.shared.addons.lock().unwrap().len();
    assert_eq!(waiting, MOST_WAITING + 1, "once is enough");
    take(&mut harness.control);
    assert!(!is_recording(&harness), "what ends something came through the full box");
    let last = harness.control.known.now(&GameId::new(ADDON));
    let newest = STANDARD.encode((MOST_WAITING - 1).to_string());
    assert_eq!(last["the-finals/score"], newest);
    harness.end();
}

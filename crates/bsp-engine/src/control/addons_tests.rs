//! What add-ons say and want, on the control thread: the facts in the clips they were true at, the
//! moments, and who a recording belongs to (module doc of `addons`).

use std::sync::Mutex;

use backspin_contract::clip::Span;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bsp_integration::{Said, SaidEvent};
use bsp_model::clip::{ClipKind, Sidecar};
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
    harness.control.addons = Addons::new(Arc::new(tell), RunBook::default());
    (harness, told)
}

fn door(harness: &Harness) -> AddonDoor {
    AddonDoor {
        shared: Arc::clone(&harness.control.shared),
        sender: harness.control.sender.clone(),
        clock: harness.control.clock.clone(),
        tell: Arc::clone(&harness.control.addons.tell),
    }
}

/// The host says it, and the control thread takes it.
fn hears(harness: &mut Harness, said: FromHost) -> u64 {
    let number = door(harness).say(said);
    take(&mut harness.control, Until::Piece);
    number
}

fn step_of(addon: &str, ops: Vec<RecorderOp>) -> FromHost {
    FromHost::Step { addon: addon.to_owned(), ops, answer: None }
}

fn says(harness: &mut Harness, addon: &str, ops: Vec<RecorderOp>) {
    hears(harness, step_of(addon, ops));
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
    hears(harness, FromHost::Order { order, addon, op });
}

/// The run the host was told of.
fn run_of(harness: &Harness, game: &str) -> RunId {
    let game = GameId::new(game);
    let run = harness.control.runs.iter().find(|run| *run.game() == game);
    run.map(|run| run.told.id).expect("the game runs")
}

fn records(run: RunId) -> RecorderOp {
    RecorderOp::Record { run, title: "Ranked".to_owned() }
}

fn record(harness: &mut Harness, name: &str) {
    let run = run_of(harness, ADDON);
    order(harness, name, records(run));
}

fn release(harness: &mut Harness, order: &str) {
    hears(harness, FromHost::Release(order.to_owned()));
}

fn presses_the_key(harness: &mut Harness) {
    let at = harness.control.clock.now();
    harness.control.command(&PipelineCommand::ToggleRecording { at });
}

/// The switch in the app or the tray, which shows the recording that runs.
fn switches_off(harness: &mut Harness) {
    let (id, at) = (harness.control.recording_id().unwrap(), harness.control.clock.now());
    harness.control.command(&PipelineCommand::StopRecording { id, at });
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
    presses_the_key(&mut harness);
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
    presses_the_key(&mut harness);
    assert_eq!(harness.control.recording.as_ref().map(|(number, _)| *number), number, "no gap");
    assert_eq!(ends(&told), [ended("one", Some(FaultKind::Declined))]);
    release(&mut harness, "one");
    assert!(is_recording(&harness), "its end does nothing any more");
    presses_the_key(&mut harness);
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
    switches_off(&mut harness);
    assert!(!is_recording(&harness));
    record(&mut harness, "two");
    let refused =
        [ended("one began", None), ended("one", None), ended("two", Some(FaultKind::Declined))];
    assert_eq!(ends(&told), refused);

    harness.control.addons.opened(&GameId::new("cs2"));
    record(&mut harness, "two again");
    assert_eq!(ends(&told), [ended("two again", Some(FaultKind::Declined))], "another game's");
    harness.control.addons.opened(&GameId::new(ADDON));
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
        hears(harness, FromHost::Silent(addon.to_owned()));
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
    let run = runs[0].id;
    record(&mut harness, "one");
    effects::end_runs(&mut harness.control);
    let said = told.take();
    let over =
        |said: &ToHost| matches!(said, ToHost::Ended { order, result: Ok(_) } if order == "one");
    assert!(said.iter().any(over), "{said:?}");
    order(&mut harness, "two", records(run));
    assert_eq!(ends(&told), [ended("two", Some(FaultKind::Missing))], "its run is over");
    harness.end();
}

/// A game the user switches away from still runs: the host hears that the other one is in front, and
/// of an end only when the game is gone.
#[test]
fn a_game_that_only_lost_the_front_has_not_ended() {
    let mut harness = Harness::with_runs("addon-two-games", Scope::default(), settings());
    let told = Told::default();
    let to = told.clone();
    let tell = Arc::new(move |said| to.0.lock().unwrap().push(said));
    harness.control.addons = Addons::new(tell, RunBook::default());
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
    let run = run_of(&harness, ADDON);
    order(&mut harness, "for the finals", records(run));
    assert_eq!(ends(&told), [ended("for the finals", Some(FaultKind::Busy))], "never of the other");
    assert!(!is_recording(&harness));
    harness.gone(&finals);
    assert_eq!(running(&mut harness), [["cs2"]]);
    harness.end();
}

/// A game that was closed has ended for the add-ons when its last clip is written: they hear of
/// the clip first.
#[test]
fn the_end_of_a_game_is_told_after_its_last_clip() {
    let mut harness = Harness::with_runs("addon-last-clip", Scope::default(), settings());
    let told = Told::default();
    let to = told.clone();
    let tell = Arc::new(move |said| to.0.lock().unwrap().push(said));
    harness.control.addons = Addons::new(tell, RunBook::default());
    let finals = GameId::new(ADDON);
    harness.focus(Some(&finals));
    harness.see(&finals, 1);
    harness.run_to(at(30));
    follow_games(&mut harness.control);
    let run = run_of(&harness, ADDON);
    clips::save_manual(&mut harness.control, None, at(30)).unwrap();
    told.take();
    harness.gone(&finals);
    follow_games(&mut harness.control);
    let said = told.take();
    let [ToHost::Running(runs)] = said.as_slice() else { panic!("{said:?}") };
    assert_eq!(runs.iter().map(|run| run.id).collect::<Vec<_>>(), [run], "its clip is to come");
    assert_ne!(runs[0].ended, Time::default(), "though it was closed");

    let _clip = harness.clips(ClipKind::Manual, 1);
    follow_games(&mut harness.control);
    let said = told.take();
    assert!(
        matches!(said.as_slice(), [ToHost::Saved(_), ToHost::Running(runs)] if runs.is_empty())
    );
    harness.end();
}

/// The same process is the same run for a new engine, as after a lock; the game started again is
/// another one.
#[test]
fn a_run_keeps_its_name_through_a_new_engine() {
    let (book, cs2) = (RunBook::default(), GameId::new("cs2"));
    let first = book.open((&cs2, 7), "Counter-Strike 2", Time(1_000));
    let again = book.open((&cs2, 7), "Counter-Strike 2", Time(9_000));
    assert_eq!(first, again);
    let other = book.open((&cs2, 8), "Counter-Strike 2", Time(1_000));
    assert_ne!(first.id, other.id, "also when the clock says the same");
    book.keep(std::slice::from_ref(&other));
    assert_ne!(book.open((&cs2, 7), "Counter-Strike 2", Time(9_000)).id, first.id, "it was over");
}

/// A bookmark keeps the words of the add-on that set it, in a clip of the key and in an auto clip;
/// the key's own bookmark reads as its kind.
#[test]
fn a_bookmark_of_an_add_on_keeps_its_label() {
    let (mut harness, _) = harness("addon-bookmark", ADDON, settings());
    harness.run_to(at(20));
    says(&mut harness, ADDON, vec![RecorderOp::Bookmark { label: " Ward down ".to_owned() }]);
    harness.run_to(at(22));
    let pressed = harness.control.clock.now();
    clips::bookmark(&mut harness.control, pressed, None).unwrap();
    for second in [22, 24] {
        harness.run_to(at(second));
        harness.control.handle(detected(&GameId::new(ADDON), declared(ADDON, KILL), second));
    }
    let pressed = harness.control.clock.now();
    clips::save_manual(&mut harness.control, None, pressed).unwrap();
    harness.run_to(at(120));
    let clips = [harness.clips(ClipKind::Manual, 1).remove(0), harness.auto_clips(1).remove(0)];
    for clip in clips {
        let bookmarks = clip.markers.iter().filter(|marker| marker.kind == "bookmark");
        let labels: Vec<Option<&str>> = bookmarks.map(|own| own.label.as_deref()).collect();
        assert_eq!(labels, [Some("Ward down"), None], "{:?}", clip.kind);
    }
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
    let [ToHost::Saved(path)] = saved.as_slice() else { panic!("{saved:?}") };
    assert_eq!(Path::new(path).extension(), Some("mp4".as_ref()));
    harness.end();
}

/// The door never waits: what does not fit is refused, and what is there is taken in its order. What
/// ends a recording gets through a full one, and nothing it ended starts later.
#[test]
fn the_door_keeps_the_order_and_its_bound() {
    let (mut harness, told) = harness("addon-door", ADDON, settings());
    let door = door(&harness);
    record(&mut harness, "one");
    told.take();
    let run = run_of(&harness, ADDON);
    for number in 0..MOST_WAITING {
        door.say(step_of(ADDON, vec![score(&number.to_string())]));
    }
    let order = |name: &str, op| {
        let (order, addon) = (name.to_owned(), ADDON.to_owned());
        FromHost::Order { order, addon, op }
    };
    door.say(order("late", RecorderOp::SaveClip { length: None }));
    assert_eq!(ends(&told), [ended("late", Some(FaultKind::Busy))]);
    for _ in 0..3 {
        door.say(FromHost::Release("one".to_owned()));
        door.say(FromHost::Silent(ADDON.to_owned()));
    }
    let waiting = |harness: &Harness| harness.control.shared.addons.lock().unwrap().letters.len();
    assert_eq!(waiting(&harness), MOST_WAITING + 1, "once is enough");
    take(&mut harness.control, Until::Piece);
    assert!(!is_recording(&harness), "its end came first");
    assert_eq!(waiting(&harness), MOST_WAITING + 1 - PIECE, "and one piece of the rest");
    assert!(waits(&harness.control));
    let known = |harness: &Harness| harness.control.known.now(&GameId::new(ADDON));
    assert_eq!(known(&harness)["the-finals/score"], STANDARD.encode((PIECE - 1).to_string()));

    // An order that was let go before it was taken never starts, and nobody else's ends with it.
    take(&mut harness.control, Until::Step(u64::MAX));
    assert!(known(&harness).is_empty(), "it fell silent after its last word");
    door.say(order("two", records(run)));
    door.say(FromHost::Release("two".to_owned()));
    take(&mut harness.control, Until::Piece);
    assert!(!is_recording(&harness));
    presses_the_key(&mut harness);
    door.say(FromHost::Release("one".to_owned()));
    door.lost();
    take(&mut harness.control, Until::Piece);
    assert!(is_recording(&harness), "the user's");
    assert_eq!(ends(&told), []);
    harness.end();
}

/// Add-ons that say a lot wake the control thread once and leave its channel to the user.
#[test]
fn many_steps_wake_the_control_thread_once() {
    let (mut harness, _) = harness("addon-wakes", ADDON, settings());
    let door = door(&harness);
    let steps = |count: usize| {
        for number in 0..count {
            door.say(step_of(ADDON, vec![score(&number.to_string())]));
        }
    };
    steps(crate::control::CONTROL_MESSAGES * 2);
    assert_eq!(harness.wakes(), 1);
    take(&mut harness.control, Until::Piece);
    steps(3);
    assert_eq!(harness.wakes(), 1, "a turn took some, so the next word wakes again");
    harness.end();
}

/// Two answers of a game wait together with their steps: the event of the first says what its own
/// step said, however many came after it.
#[test]
fn a_game_answer_keeps_the_facts_of_its_own_step() {
    const LEAGUE: &str = "league-of-legends";
    let (mut harness, _) = harness("addon-answers", LEAGUE, settings());
    let game = GameId::new(LEAGUE);
    let door = door(&harness);
    harness.run_to(at(20));
    let kill = |second| {
        let time = at(second);
        SaidEvent { kind: KILL.to_owned(), value: 0, lead: TimeSpan::ZERO, time }
    };
    let answers: Vec<ControlMessage> = [("one", 18), ("two", 19)]
        .into_iter()
        .map(|(value, second)| {
            let step = Some(door.say(step_of(LEAGUE, vec![score(value)])));
            let said = Said { events: vec![kill(second)], step, ..Said::default() };
            ControlMessage::Poll(Box::new(PollUpdate::Said(game.clone(), said)), at(20))
        })
        .collect();
    for number in 0..100 {
        door.say(step_of(LEAGUE, vec![score(&number.to_string())]));
    }
    // Both are known when the first answer is taken, as when the control thread was busy.
    take(&mut harness.control, Until::Piece);
    for answer in answers {
        let until = before(&answer).expect("its step goes first");
        take(&mut harness.control, until);
        harness.control.handle(answer);
    }
    take(&mut harness.control, Until::Step(u64::MAX));
    let events: Vec<_> = harness.run(&game).events.within(at(0), at(60)).collect();
    let says = events.iter().map(|event| {
        let known = harness.control.known.of_event(&game, event);
        known["league-of-legends/score"].clone()
    });
    assert_eq!(says.collect::<Vec<_>>(), ["one", "two"].map(|value| STANDARD.encode(value)));
    harness.end();
}

/// How long a moment waits for the control thread does not move it.
#[test]
fn a_moment_lies_at_its_time_however_long_it_waited() {
    let (mut harness, _) = harness("addon-late", ADDON, settings());
    harness.run_to(at(20));
    let second_ago = Time(harness.control.clock.wall_now().as_unix_millis() - 1_000);
    let moment = Happened { kind: KILL.to_owned(), at: second_ago, value: 0.0 };
    door(&harness).say(step_of(ADDON, vec![RecorderOp::Moments(vec![moment])]));
    harness.run_to(at(24));
    take(&mut harness.control, Until::Piece);
    let run = harness.run(&GameId::new(ADDON));
    let events = run.events.within(at(0), at(60));
    assert_eq!(events.map(|event| event.time).collect::<Vec<_>>(), [at(19)]);
    harness.end();
}

/// The app's stop names the recording it showed. When that one is over, because its add-on let it
/// go a moment before, it starts nothing and ends nobody else's.
#[test]
fn a_stop_that_comes_too_late_does_nothing() {
    let (mut harness, told) = harness("addon-late-stop", ADDON, settings());
    harness.run_to(at(10));
    record(&mut harness, "one");
    let id = harness.control.recording_id().unwrap();
    let stop = |harness: &mut Harness| {
        let at = harness.control.clock.now();
        harness.control.command(&PipelineCommand::StopRecording { id, at });
    };
    release(&mut harness, "one");
    stop(&mut harness);
    assert!(!is_recording(&harness), "it did not start one");
    harness.run_to(at(12));
    record(&mut harness, "two");
    stop(&mut harness);
    assert!(is_recording(&harness), "it is another one");
    let at = harness.control.clock.now();
    harness.control.command(&PipelineCommand::StartRecording { at });
    assert!(is_recording(&harness), "a start never ends one");
    release(&mut harness, "two");
    assert!(!is_recording(&harness), "and leaves it to its owner");
    assert_eq!(ends(&told), [ended("one began", None), ended("two began", None)]);
    harness.end();
}

/// A recording says what was known at its end: not what came after the key, and nothing of an
/// add-on that is gone.
#[test]
fn a_recording_says_what_was_known_at_its_end() {
    let (mut harness, _) = harness("addon-recording-facts", ADDON, settings());
    harness.run_to(at(10));
    presses_the_key(&mut harness);
    says(&mut harness, ADDON, vec![score("one")]);
    says(&mut harness, "heart-rate", vec![score("140")]);
    let known = |harness: &Harness| harness.control.recording.as_ref().unwrap().1.known();
    assert_eq!(known(&harness).len(), 2);
    hears(&mut harness, FromHost::Silent("heart-rate".to_owned()));
    assert_eq!(known(&harness).into_keys().collect::<Vec<_>>(), ["the-finals/score"]);
    harness.run_to(at(12));
    says(&mut harness, ADDON, vec![score("two")]);
    freeze(&harness.control, at(11));
    assert_eq!(known(&harness)["the-finals/score"], STANDARD.encode("one"));
    harness.end();
}

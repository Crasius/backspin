//! Must-tests of the split (rule `testing`, pure domain logic): a game of its own with Kill on
//! (10 s before, 3 s after) and Death off, the shipped fight span (90 s) and watch (30 s), the
//! default two-minute buffer, and a ten-minute recording.

use bsp_model::event::RoundState::{Over, Playing};
use bsp_model::event::{ClipDefault, Event, EventDef, EventSource, Mark, Role, Words};
use bsp_model::game::GameId;
use bsp_model::settings::AutoClipSettings;
use bsp_model::time::{TimeSpan, Timestamp};

use super::{Piece, Recording, split};

const fn moment(id: &'static str, clip: ClipDefault) -> EventDef {
    EventDef {
        id,
        words: Words { one: "", many: "", title: "", hint: None },
        value: None,
        mark: Mark::Plain,
        clip,
        role: Role::Moment,
        counts_as: None,
        weight: 0,
    }
}

static KILL: EventDef = moment("kill", ClipDefault::new(true, 10, 3));
static DEATH: EventDef = moment("death", ClipDefault::new(false, 10, 3));
static WIN: EventDef = moment("round_win", ClipDefault::new(false, 15, 4));
const KINDS: &[&EventDef] = &[&KILL, &DEATH, &WIN];
const BUFFER: TimeSpan = TimeSpan::from_secs(120);
const DURATION: TimeSpan = TimeSpan::from_secs(600);

fn secs(s: i64) -> TimeSpan {
    TimeSpan::from_secs(s)
}

fn event(kind: &'static EventDef, at: i64) -> Event {
    Event::new(kind, Timestamp::from_hns(secs(at).as_hns()), EventSource::GameApi)
}

fn piece(start: i64, end: i64) -> Piece {
    Piece { start: secs(start), end: secs(end) }
}

fn pieces_of(settings: &AutoClipSettings, events: &[Event]) -> Vec<Piece> {
    let game = GameId::new("split-test");
    let recording = Recording {
        game: &game,
        kinds: KINDS,
        events,
        rounds: &[],
        round_ends: &[],
        duration: DURATION,
    };
    split(settings, BUFFER, recording).pieces
}

#[test]
fn each_fight_of_a_recording_becomes_one_piece_with_the_kinds_rolls() {
    // 50 s and 60 s are one fight; 300 s is a fight of its own; the death makes no clip.
    let events = [event(&KILL, 300), event(&KILL, 50), event(&DEATH, 200), event(&KILL, 60)];
    let pieces = pieces_of(&AutoClipSettings::default(), &events);
    assert_eq!(pieces, vec![piece(40, 63), piece(290, 303)]);
}

#[test]
fn a_piece_keeps_only_the_part_the_recording_holds() {
    let events = [event(&KILL, 4), event(&KILL, 599)];
    let pieces = pieces_of(&AutoClipSettings::default(), &events);
    assert_eq!(pieces, vec![piece(0, 7), piece(589, 600)]);
}

#[test]
fn a_game_whose_auto_clips_are_off_splits_into_nothing() {
    let settings = AutoClipSettings {
        disabled_games: vec![GameId::new("split-test")],
        ..AutoClipSettings::default()
    };
    let game = GameId::new("split-test");
    let events = [event(&KILL, 50)];
    let recording = Recording {
        game: &game,
        kinds: KINDS,
        events: &events,
        rounds: &[],
        round_ends: &[],
        duration: DURATION,
    };
    let result = split(&settings, BUFFER, recording);
    assert_eq!(result.pieces, Vec::<Piece>::new());
    assert_eq!(result.stats.game_skipped, 1);
}

#[test]
fn the_recordings_rounds_part_two_kills_the_fight_span_would_join() {
    let game = GameId::new("split-test");
    let events = [event(&KILL, 50), event(&KILL, 100)];
    let at = |s: i64| Timestamp::from_hns(secs(s).as_hns());
    let rounds = [(at(40), Playing), (at(70), Over), (at(80), Playing)];
    let settings = AutoClipSettings::default();
    let split_with = |rounds| {
        let recording = Recording {
            game: &game,
            kinds: KINDS,
            events: &events,
            rounds,
            round_ends: &[],
            duration: DURATION,
        };
        split(&settings, BUFFER, recording).pieces
    };
    assert_eq!(split_with(&rounds), vec![piece(40, 53), piece(90, 103)], "one clip per round");
    assert_eq!(split_with(&[]), vec![piece(40, 103)], "one fight without the rounds");
}

/// A recording without a course: its round win cuts the fight there. A kill after the
/// win (inside the watch) still joins the round's clip; the next round's kill, inside the fight
/// span, makes a clip of its own. With round states the course decides and the wins cut nothing.
#[test]
fn a_round_win_cuts_the_fight_of_a_recording_without_rounds() {
    let game = GameId::new("split-test");
    let events = [event(&KILL, 100), event(&WIN, 110), event(&KILL, 120), event(&KILL, 170)];
    let at = |s: i64| Timestamp::from_hns(secs(s).as_hns());
    let settings = AutoClipSettings::default();
    let split_with = |rounds, round_ends| {
        let (events, duration) = (&events[..], DURATION);
        let recording =
            Recording { game: &game, kinds: KINDS, events, rounds, round_ends, duration };
        split(&settings, BUFFER, recording).pieces
    };
    let ends: &[&str] = &["round_win"];
    assert_eq!(split_with(&[], ends), vec![piece(90, 123), piece(160, 173)], "cut at the win");
    assert_eq!(split_with(&[], &[]), vec![piece(90, 173)], "one fight without the cut");
    let played = [(at(0), Playing)];
    assert_eq!(split_with(&played, ends), vec![piece(90, 173)], "the course decides");
}

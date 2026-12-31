//! Profiles that read numbers (`bsp_detect::counts`: the players alive in Counter-Strike 2). What
//! a number means stands in the game's own code, so a run plays the clip to both, as the recorder
//! does (`bsp_engine::detect`, Numbers).
//!
//! - **Payloads.** The label file of such a clip holds what the game pushed meanwhile, each body
//!   with its second on the clip: recorded ones, or ones written after the moments a clip's
//!   markers name. They go to the game's code (`bsp_integration::Native`) before the tick they
//!   came before.
//! - **Looking.** The detector ticks only while that code asks for the numbers, and starts anew
//!   with each look. What it told goes to the code.
//! - **One detector** goes from clip to clip in their files' order, as it goes from round to round
//!   in a match: where the numbers stand is looked for once, not in every clip. So a run holds the
//!   clips of one player with one set of the game's settings.
//! - **Events.** What the code then says is a detection when it is of a kind the game's HUD
//!   source fires (`SourceAbout::fires`); every other kind is the payloads' own word and measures
//!   nothing. A detection lies where its event does.
//! - **Numbers.** The label file also names the numbers the review read off the frames, each over
//!   the span they stood. Every tick inside a span is held against it ([`Tally`]); one within half
//!   a tick of its ends is not, since it may show the frame beside it. `numbers.csv` has every
//!   tick that looked.

use std::slice::Iter;

use bsp_detect::counts::glyph::Read;
use bsp_detect::profile::Profile;
use bsp_detect::{Detector, Fired};
use bsp_integration::{Game, GameAnswer, GameAsk, GameCode, Memory, Native, Said};
use bsp_model::detect::{ClassMasks, Counts};
use bsp_model::game::GameSource;
use bsp_model::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::labels::LabelFile;

/// What the game pushed at `time_s`, in seconds from the clip's start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payload {
    pub time_s: f64,
    pub body: serde_json::Value,
}

/// Both numbers of the picture over a span of the clip, `[start, end]` in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Numbers {
    pub span_s: [f64; 2],
    pub left: u8,
    pub right: u8,
}

/// The ticks that looked at the picture inside the labelled spans.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Tally {
    /// Both numbers were read and are the labelled ones.
    pub right: u32,
    /// One of them was read as another number.
    pub wrong: u32,
    /// Neither was wrong, and one or both were not read.
    pub unread: u32,
    /// The numbers handed to the game's code that were not the labelled ones.
    pub told_wrong: u32,
}

impl Tally {
    pub const fn add(self, other: Self) -> Self {
        Self {
            right: self.right + other.right,
            wrong: self.wrong + other.wrong,
            unread: self.unread + other.unread,
            told_wrong: self.told_wrong + other.told_wrong,
        }
    }
}

/// One tick that looked, for `numbers.csv`: what was read, in which form, and the label.
pub struct Look<'a> {
    pub read: [Option<u8>; 2],
    /// What the cells looked like, sure or not.
    pub seen: [Option<Read>; 2],
    pub form: &'a str,
    pub label: Option<[u8; 2]>,
}

/// A clip played to the game's code (module doc).
pub struct Play<'a> {
    game: &'static Game,
    code: Native,
    payloads: Iter<'a, Payload>,
    numbers: &'a [Numbers],
    half_tick_s: f64,
    memory: Memory,
    /// The code asks for the numbers.
    looks: bool,
    label: Option<[u8; 2]>,
    pub tally: Tally,
    /// What the code wants in the recorder's log.
    pub notes: Vec<String>,
}

impl<'a> Play<'a> {
    /// `None` for a profile that reads no numbers.
    pub fn new(profile: &Profile, labels: &'a LabelFile, fps: u32) -> Result<Option<Self>, String> {
        if profile.counts().is_none() {
            return Ok(None);
        }
        let game = bsp_games::crates::whole(profile.game())
            .ok_or_else(|| format!("{}: no code for its numbers", profile.game().as_str()))?;
        Ok(Some(Self {
            game,
            code: Native::new(game),
            payloads: labels.payloads.iter(),
            numbers: &labels.numbers,
            half_tick_s: 0.5 / f64::from(fps),
            memory: Memory::default(),
            looks: false,
            label: None,
            tally: Tally::default(),
            notes: Vec::new(),
        }))
    }

    /// The tick at `t` seconds, `time` on the detector's clock: the payloads up to it, then the
    /// picture when the game's code asks for it. The events of the HUD's kinds.
    pub fn tick(
        &mut self,
        (t, time): (f64, Timestamp),
        masks: &[ClassMasks],
        detector: &mut Detector,
    ) -> Result<Vec<Fired>, String> {
        let mut fired = Vec::new();
        while let Some(payload) = self.payloads.as_slice().first().filter(|next| next.time_s <= t) {
            self.payloads.next();
            #[expect(clippy::cast_possible_truncation, reason = "seconds of a clip fit i64 hns")]
            let at = Timestamp::from_hns((payload.time_s * 1e7).round() as i64);
            let bodies = vec![(payload.body.to_string(), at)];
            let memory = std::mem::take(&mut self.memory);
            fired.extend(self.ask(GameAsk::Push { bodies, memory }, detector)?);
        }
        self.label = None;
        if self.looks {
            detector.tick(time, masks);
            let inside = |span: &&Numbers| {
                t - span.span_s[0] > self.half_tick_s && span.span_s[1] - t > self.half_tick_s
            };
            self.label = self.numbers.iter().find(inside).map(|span| [span.left, span.right]);
            let told = detector.take_counts();
            self.count(detector, told);
            if let Some(counts) = told {
                let memory = std::mem::take(&mut self.memory);
                fired.extend(self.ask(GameAsk::Seen { counts, memory }, detector)?);
            }
        }
        Ok(fired)
    }

    /// The last tick, when it looked.
    pub fn look<'b>(&self, detector: &'b Detector) -> Option<Look<'b>> {
        let rule = detector.counts().filter(|_| self.looks)?;
        let form = rule.form().map_or("", |form| &**form);
        Some(Look { read: rule.last(), seen: rule.reads(), form, label: self.label })
    }

    /// Asks the game's code, keeps what it wants to know next time and whether it looks.
    fn ask(&mut self, ask: GameAsk, detector: &mut Detector) -> Result<Vec<Fired>, String> {
        let answer = self.code.ask(ask);
        let GameAnswer::Pushed(said, memory) = answer else {
            return Err(format!("{}: {answer:?}", self.game.name));
        };
        self.memory = memory;
        let mut fired = Vec::new();
        for said in said {
            let Said { events, wants_counts, notes, .. } =
                said.ok_or_else(|| format!("{}: a payload of no shape it reads", self.game.name))?;
            if wants_counts && !self.looks {
                detector.rest();
            }
            self.looks = wants_counts;
            self.notes.extend(notes);
            let events = events.iter().filter_map(|event| event.received(self.game.events));
            let of_the_hud = events.filter(|event| fires(self.game).contains(&event.kind.id()));
            fired.extend(of_the_hud.map(|event| Fired { event, banner: event.time }));
        }
        Ok(fired)
    }

    fn count(&mut self, detector: &Detector, told: Option<Counts>) {
        let (Some(label), Some(rule)) = (self.label, detector.counts()) else { return };
        let read = rule.last();
        let is_wrong = read.iter().zip(label).any(|(read, label)| read.is_some_and(|r| r != label));
        if is_wrong {
            self.tally.wrong += 1;
        } else if read.iter().all(Option::is_some) {
            self.tally.right += 1;
        } else {
            self.tally.unread += 1;
        }
        if told.is_some_and(|told| [told.left.value, told.right.value] != label) {
            self.tally.told_wrong += 1;
        }
    }
}

/// The kinds `game`'s HUD source fires.
pub fn fires(game: &Game) -> Vec<&'static str> {
    let about = game.about_of(GameSource::ScreenRules);
    about.map_or(Vec::new(), |about| about.fires.to_vec())
}

#[cfg(test)]
mod tests {
    use bsp_detect::synthetic::row::{Ground, Row, numbers};
    use bsp_model::game::GameId;
    use bsp_model::time::TimeSpan;

    use super::*;

    fn payload(time_s: f64, kills: u8, round: &str) -> Payload {
        let body = format!(
            r#"{{"provider":{{"steamid":"1"}},
                 "map":{{"mode":"competitive","name":"de_mirage","phase":"live"}},"round":{round},
                 "player":{{"steamid":"1","team":"CT","state":{{"health":100,"round_kills":{kills}}}}}}}"#
        );
        Payload { time_s, body: serde_json::from_str(&body).unwrap() }
    }

    /// Counter-Strike 2's own code hears the payloads and what the detector read off the drawn
    /// frames: the round the player wins alone is one detection, and every tick inside a labelled
    /// span is held against it, here against one the review got wrong as well.
    #[test]
    fn a_clip_is_played_to_the_games_own_code_and_its_numbers_to_the_labels() {
        let game = bsp_games::by_id(&GameId::new("cs2")).unwrap();
        let profile = Profile::for_game(game, None).unwrap();
        let labels = LabelFile {
            clip: "clip.mp4".to_owned(),
            window_s: [0.0, 40.0],
            events: Vec::new(),
            payloads: vec![
                payload(0.0, 0, r#"{"phase":"live"}"#),
                payload(35.0, 1, r#"{"phase":"live"}"#),
                payload(36.0, 2, r#"{"phase":"over","win_team":"CT"}"#),
            ],
            numbers: vec![
                Numbers { span_s: [0.0, 30.0], left: 2, right: 3 },
                Numbers { span_s: [31.0, 34.0], left: 1, right: 3 },
                Numbers { span_s: [34.0, 35.0], left: 1, right: 2 },
            ],
        };
        let mut play = Play::new(&profile, &labels, 10).unwrap().expect("a profile with numbers");
        let mut detector = Detector::new(&profile);
        let draw = |values| [numbers(&profile, Row::of(0), values, (215.0, Ground::Even(35.0)))];
        let (before, alone) = (draw([2, 3]), draw([1, 3]));
        let mut fired = Vec::new();
        for tick in 0..=360_u32 {
            let masks = if tick < 305 { &before } else { &alone };
            let time = Timestamp::from_hns(i64::from(tick) * 1_000_000);
            let t = f64::from(tick) / 10.0;
            fired.extend(play.tick((t, time), masks, &mut detector).unwrap());
        }
        let [Fired { event, .. }] = fired.as_slice() else { panic!("{fired:?}") };
        assert_eq!((event.kind.id(), event.value), ("clutch", 3));
        assert_eq!(event.time, Timestamp::from_hns(360_000_000), "as the round was won");
        assert_eq!(event.lead, TimeSpan::from_millis(5_500), "from the first frame alone");
        let Tally { right, wrong, unread, told_wrong } = play.tally;
        assert_eq!(wrong, 9, "the span the review got wrong, without its ends");
        assert_eq!((right + unread, told_wrong), (299 + 29, 0));
        assert!(right > 100, "the row is found before the numbers matter, {unread} ticks unread");
        assert!(play.look(&detector).is_none(), "nobody looks once the round is over");
    }
}

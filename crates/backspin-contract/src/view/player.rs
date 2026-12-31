//! A clip's player in a view: what the view says of it ([`Played`]), what of it stands where
//! ([`PlayerPart`]), what a hand does to it ([`Steer`]) and how it goes ([`Playing`]).
//!
//! **It never starts by itself.** Only [`Steer`] plays it, and that comes of a press of the user's
//! ([`super::Gesture::is_press`]). What a view says moves and bounds it.
//!
//! **Whose time it is.** Whoever has a real player says in every frame where that is
//! ([`Playing::stands`]), and what [`Playing::steer`] gives back is theirs to do. Without one, in an
//! add-on's tests and in a picture of a view, the time that goes by plays it.

use serde::{Deserialize, Serialize};

use super::Value;
use crate::clip::{ClipId, Span};
use crate::is_default;
use crate::op::Track;

/// What a view says of a player.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Played {
    pub clip: ClipId,
    /// As the add-on knows it.
    pub length: Span,
    /// Where it stands at first. Another time than before brings it there, playing or not.
    #[serde(skip_serializing_if = "is_default")]
    pub at: Span,
    /// It plays from the first to the second one again and again. The user can still go anywhere:
    /// beyond them it stands, and playing begins at the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeats: Option<[Span; 2]>,
    /// The add-on hears when playing comes to one of these: its place among them as
    /// [`Value::Index`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reaches: Vec<Span>,
    /// It hears as [`Value::Number`], in seconds, where the picture stands still after the user moved
    /// it.
    #[serde(skip_serializing_if = "is_default")]
    pub tells_rest: bool,
    /// What is heard of the clip, `None` for all of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracks: Option<Vec<Track>>,
}

impl Played {
    /// The most times a player tells of (our own number): more than a clip has moments.
    pub const REACHES: usize = 256;
    /// The most players of one view (our own number). One of them plays at a time.
    pub const PLAYERS: usize = 8;

    /// The part that repeats, in seconds.
    pub fn part(&self) -> Option<(f64, f64)> {
        let [from, to] = self.repeats?.map(Span::secs);
        (from < to).then_some((from, to))
    }

    /// Whether `at` lies outside of the part that repeats: nothing plays there.
    pub fn is_beyond(&self, at: f64) -> bool {
        self.part().is_some_and(|(from, to)| at < from || at >= to)
    }
}

/// The speeds a clip plays at, in percent of the one it was recorded at, the slowest first.
pub const SPEEDS: [u16; 7] = [25, 50, 75, 100, 125, 150, 200];

/// That of the [`SPEEDS`] nearest to so many `times` the recorded one.
pub fn speed_near(times: f32) -> u16 {
    let away = |own: &u16| (f32::from(*own) / 100.0 - times).abs();
    SPEEDS.into_iter().min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or(100)
}

/// What of a player a node shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PlayerPart {
    /// The picture with the controls below it.
    #[default]
    Whole,
    Picture,
    /// The clip's row of pictures with the playhead. The user goes to a place on it.
    Strip,
    Controls,
    /// The round button of the controls.
    PlayButton,
}

/// What a hand does to a player, and [`Steer::Bring`], which the add-on does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Steer {
    PlayOrPause,
    Play(bool),
    /// In seconds, as all times here.
    GoTo(f64),
    /// The same while the user holds it.
    Drag(f64),
    /// The same by a pointer that comes over something: it opens no clip and takes no other player's place.
    Pass(f64),
    /// So many pictures on, or back.
    Step(i32),
    /// So many times as fast as it was recorded: at the nearest of the [`SPEEDS`].
    Speed(f32),
    /// The view says another start.
    Bring(f64),
}

/// How a player is in a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerNow {
    pub at: f64,
    pub is_playing: bool,
    /// It stands, and the picture of `at` is on the screen.
    pub is_at_rest: bool,
    /// How often the user took it somewhere: such a way does not come to what lies on it.
    pub jumps: u32,
    /// The same for how often what the view says brought it somewhere, which is no news to the
    /// add-on.
    pub brought: u32,
    /// So many times as fast as it was recorded.
    pub speed: f32,
}

impl Default for PlayerNow {
    /// It stands at the start.
    fn default() -> Self {
        Self { at: 0.0, is_playing: false, is_at_rest: true, jumps: 0, brought: 0, speed: 1.0 }
    }
}

/// A player as it goes.
#[derive(Clone, Debug)]
pub(super) struct Playing {
    now: PlayerNow,
    /// Since when it plays from `now.at`, where the time that goes by plays it.
    since: f64,
    is_real: bool,
    /// The last place at rest the add-on knows of. `None` while the next one is its own doing.
    rests_at: Option<f64>,
    tells: Vec<Value>,
}

/// A step in a player nobody shows: how long a picture is there.
const PICTURE: f64 = 1.0 / 60.0;

impl Playing {
    pub(super) fn new(own: &Played) -> Self {
        let at = own.at.secs();
        Self {
            now: PlayerNow { at, ..PlayerNow::default() },
            since: 0.0,
            is_real: false,
            rests_at: None,
            tells: Vec::new(),
        }
    }

    pub(super) const fn is_playing(&self) -> bool {
        self.now.is_playing
    }

    /// Whether the time that goes by moves it.
    pub(super) const fn is_moving(&self) -> bool {
        self.now.is_playing && !self.is_real
    }

    pub(super) fn at(&self, own: &Played, now: f64) -> f64 {
        if !self.is_moving() {
            return self.now.at;
        }
        let at = self.now.at + (now - self.since) * f64::from(self.now.speed);
        match own.part() {
            Some((from, to)) if at >= to => from + (at - from).rem_euclid(to - from),
            Some(_) => at,
            None => at.min(own.length.secs()),
        }
    }

    /// How it is at the time `now`.
    pub(super) fn now(&self, own: &Played, now: f64) -> PlayerNow {
        PlayerNow { at: self.at(own, now), ..self.now }
    }

    /// The view says `new` of it where it said `before`. What comes back is as with [`Self::steer`].
    pub(super) fn follow(&mut self, before: &Played, new: &Played, now: f64) -> Option<Steer> {
        self.pass(before, now);
        let is_brought = before.at != new.at;
        let order = is_brought.then(|| self.steer(new, Steer::Bring(new.at.secs()), now));
        if self.is_moving() && new.is_beyond(self.now.at) {
            self.now.at = new.part().map_or(self.now.at, |(from, _)| from);
        }
        order.flatten()
    }

    /// Somebody shows it, and this is where it is.
    pub(super) fn stands(&mut self, own: &Played, now: PlayerNow) {
        let before = std::mem::replace(&mut self.now, now);
        self.is_real = true;
        let is_taken = before.jumps != now.jumps;
        if before.is_playing && !is_taken && before.brought == now.brought {
            match own.part() {
                Some((from, to)) if now.at < before.at => {
                    self.comes_to(own, |at| at > before.at && at <= to);
                    self.comes_to(own, |at| at >= from && at <= now.at);
                }
                _ => self.comes_to(own, |at| at > before.at && at <= now.at),
            }
        }
        if is_taken || now.is_playing {
            self.is_taken();
        }
        self.rest(own);
    }

    /// It does `to`, or that comes back for whoever shows it to do.
    pub(super) fn steer(&mut self, own: &Played, to: Steer, now: f64) -> Option<Steer> {
        if matches!(to, Steer::Bring(_)) {
            self.rests_at = None;
        }
        if self.is_real {
            return Some(to);
        }
        self.pass(own, now);
        if !matches!(to, Steer::Bring(_) | Steer::Speed(_)) {
            self.is_taken();
        }
        match to {
            Steer::PlayOrPause => self.play(own, !self.now.is_playing, now),
            Steer::Play(is_on) => self.play(own, is_on, now),
            Steer::GoTo(at) | Steer::Pass(at) => {
                self.go(at.clamp(0.0, own.length.secs()), now);
                self.now.is_playing &= !own.is_beyond(at);
            }
            Steer::Drag(at) => {
                self.now.is_playing = false;
                self.go(at.clamp(0.0, own.length.secs()), now);
            }
            Steer::Step(pictures) => {
                self.now.is_playing = false;
                let at = self.now.at + f64::from(pictures) * PICTURE;
                self.go(at.clamp(0.0, own.length.secs()), now);
            }
            Steer::Speed(speed) => self.now.speed = f32::from(speed_near(speed)) / 100.0,
            Steer::Bring(at) => self.go(at.clamp(0.0, own.length.secs()), now),
        }
        None
    }

    const fn go(&mut self, at: f64, now: f64) {
        (self.now.at, self.since) = (at, now);
    }

    fn play(&mut self, own: &Played, is_on: bool, now: f64) {
        self.now.is_playing = is_on;
        let is_over = own.repeats.is_none() && self.now.at >= own.length.secs();
        if is_on && (is_over || own.is_beyond(self.now.at)) {
            self.now.at = own.part().map_or(0.0, |(from, _)| from);
        }
        self.since = now;
    }

    /// Where it stands next is the user's doing.
    fn is_taken(&mut self) {
        self.rests_at.get_or_insert(f64::NAN);
    }

    /// Another player plays now.
    pub(super) fn gives_way(&mut self, own: &Played, now: f64) {
        if self.is_moving() {
            self.steer(own, Steer::Play(false), now);
        }
    }

    /// Time went by up to `now`.
    pub(super) fn pass(&mut self, own: &Played, now: f64) {
        if !self.is_moving() {
            return;
        }
        let mut left = (now - self.since) * f64::from(self.now.speed);
        self.since = now;
        let end = own.part().map_or(own.length.secs(), |(_, to)| to);
        while left > 0.0 && self.now.is_playing {
            let before = self.now.at;
            let step = left.min(end - before);
            self.now.at = before + step;
            left -= step;
            self.comes_to(own, |at| at > before && at <= before + step);
            if self.now.at < end {
                continue;
            }
            if let Some((from, _)) = own.part() {
                self.now.at = from;
                self.comes_to(own, |at| at.to_bits() == from.to_bits());
            } else {
                self.now.is_playing = false;
            }
        }
    }

    fn comes_to(&mut self, own: &Played, is_there: impl Fn(f64) -> bool) {
        let all = own.reaches.iter().zip(0..).filter(|(at, _)| is_there(at.secs()));
        let mut all: Vec<_> = all.collect();
        all.sort();
        self.tells.extend(all.into_iter().map(|(_, index)| Value::Index(index)));
    }

    /// It may stand somewhere new.
    fn rest(&mut self, own: &Played) {
        let is_at_rest = if self.is_real { self.now.is_at_rest } else { !self.now.is_playing };
        if !is_at_rest {
            return;
        }
        let at = self.now.at;
        let before = self.rests_at.replace(at);
        if own.tells_rest && before.is_some_and(|before| before.to_bits() != at.to_bits()) {
            self.tells.push(Value::Number(at));
        }
    }

    /// What the add-on is to hear since it was asked last.
    pub(super) fn tells(&mut self, own: &Played, now: f64) -> Vec<Value> {
        self.pass(own, now);
        self.rest(own);
        std::mem::take(&mut self.tells)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::secs;

    /// Twenty seconds of a clip, with something at 5 and at 12.
    fn clip() -> Played {
        let reaches = vec![secs(12), secs(5)];
        Played { length: secs(20), reaches, tells_rest: true, ..Played::default() }
    }

    #[test]
    fn it_tells_what_playing_comes_to_and_where_it_rests() {
        let own = clip();
        let mut player = Playing::new(&own);
        assert_eq!(player.tells(&own, 100.0), [], "nobody plays it");
        player.steer(&own, Steer::PlayOrPause, 100.0);
        assert_eq!(player.tells(&own, 104.0), []);
        assert_eq!(player.tells(&own, 106.0), [Value::Index(1)]);
        player.steer(&own, Steer::GoTo(14.0), 106.0);
        assert_eq!(player.tells(&own, 107.0), [], "the user went over it");
        player.steer(&own, Steer::Play(false), 107.0);
        assert_eq!(player.tells(&own, 108.0), [Value::Number(15.0)]);
        assert_eq!(player.tells(&own, 109.0), [], "once");
        player.steer(&own, Steer::Play(true), 110.0);
        assert_eq!(player.tells(&own, 200.0), [Value::Number(20.0)], "it is over");
        assert!(!player.is_playing());
    }

    #[test]
    fn a_part_repeats_and_beyond_it_the_picture_stands() {
        let own = Played { repeats: Some([secs(10), secs(14)]), ..clip() };
        let mut player = Playing::new(&own);
        player.steer(&own, Steer::Play(true), 0.0);
        assert_eq!(player.at(&own, 1.0).to_bits(), 11.0_f64.to_bits(), "it begins where that does");
        assert_eq!(player.at(&own, 9.0).to_bits(), 11.0_f64.to_bits());
        assert_eq!(player.tells(&own, 9.0), [Value::Index(0), Value::Index(0)], "each time");
        player.steer(&own, Steer::GoTo(3.0), 9.0);
        assert!(!player.is_playing(), "the user looks at what is left out");
        // Another part takes a player that plays along.
        player.steer(&own, Steer::Play(true), 9.0);
        let new = Played { repeats: Some([secs(1), secs(3)]), ..own.clone() };
        player.follow(&own, &new, 10.0);
        assert_eq!(player.at(&new, 10.0).to_bits(), 1.0_f64.to_bits());
    }

    #[test]
    fn where_the_add_on_brings_it_is_no_news_to_the_add_on() {
        let own = clip();
        let mut player = Playing::new(&own);
        let new = Played { at: secs(8), ..own.clone() };
        player.follow(&own, &new, 1.0);
        assert_eq!(player.tells(&new, 1.0), []);
        assert_eq!(player.at(&new, 1.0).to_bits(), 8.0_f64.to_bits());
        player.steer(&new, Steer::Step(-1), 1.0);
        assert_eq!(player.tells(&new, 1.0).len(), 1, "the user took it one picture back");
    }

    #[test]
    fn a_real_player_says_where_it_is_and_gets_the_orders() {
        let own = Played { repeats: Some([secs(4), secs(13)]), ..clip() };
        let mut player = Playing::new(&own);
        let at = |at, is_playing: bool, jumps| {
            let is_at_rest = !is_playing;
            PlayerNow { at, is_playing, is_at_rest, jumps, ..PlayerNow::default() }
        };
        player.stands(&own, at(0.0, false, 0));
        assert_eq!(player.steer(&own, Steer::Play(true), 0.0), Some(Steer::Play(true)));
        assert!(!player.is_playing(), "it plays when that player does");
        player.stands(&own, at(4.0, true, 0));
        player.stands(&own, at(12.5, true, 0));
        let both = [Value::Index(1), Value::Index(0)];
        assert_eq!(player.tells(&own, 9.0), both, "one after the other");
        player.stands(&own, at(5.5, true, 0));
        assert_eq!(player.tells(&own, 9.0), [Value::Index(1)], "around the end of the part");
        player.stands(&own, at(12.5, true, 1));
        assert_eq!(player.tells(&own, 9.0), [], "the user went there");
        player.stands(&own, PlayerNow { is_at_rest: false, ..at(12.6, false, 1) });
        assert_eq!(player.tells(&own, 9.0), [], "its picture is on its way");
        player.stands(&own, at(12.6, false, 1));
        assert_eq!(player.tells(&own, 9.0), [Value::Number(12.6)]);
        // It lands on the picture that is there, not on the time the add-on says.
        let new = Played { at: secs(8), ..own.clone() };
        assert_eq!(player.follow(&own, &new, 9.0), Some(Steer::Bring(8.0)));
        player.stands(&new, at(7.99, false, 1));
        assert_eq!(player.tells(&new, 9.0), []);
        player.stands(&new, at(9.0, false, 2));
        assert_eq!(player.tells(&new, 9.0), [Value::Number(9.0)]);
    }

    /// Regression: a view that brought a playing clip past a moment heard that playing came to it.
    #[test]
    fn where_the_add_on_brings_a_playing_clip_it_passes_nothing() {
        let own = clip();
        let mut player = Playing::new(&own);
        let at = |at, brought| {
            let (is_playing, is_at_rest) = (true, false);
            PlayerNow { at, is_playing, is_at_rest, brought, ..PlayerNow::default() }
        };
        player.stands(&own, at(2.0, 0));
        player.stands(&own, at(10.0, 1));
        assert_eq!(player.tells(&own, 9.0), [], "over what lies at 5");
        player.stands(&own, at(12.5, 1));
        assert_eq!(player.tells(&own, 9.0), [Value::Index(0)], "it plays on from there");
        let part = Played { repeats: Some([secs(4), secs(13)]), ..own };
        player.stands(&part, at(5.5, 2));
        assert_eq!(player.tells(&part, 9.0), [], "nor is that the end of the part");
    }

    /// Regression: without a real player a clip ran three times as fast, which no player does.
    #[test]
    fn it_plays_at_the_nearest_speed_there_is() {
        let own = clip();
        let mut player = Playing::new(&own);
        player.steer(&own, Steer::Speed(3.0), 0.0);
        player.steer(&own, Steer::Play(true), 0.0);
        assert_eq!(player.at(&own, 1.0).to_bits(), 2.0_f64.to_bits());
        assert_eq!([0.0, 0.3, 0.9, 1.0, 9.0].map(speed_near), [25, 25, 100, 100, 200]);
    }
}

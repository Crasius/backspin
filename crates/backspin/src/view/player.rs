//! A clip's player, which a view steers.
//!
//! ```ignore
//! fn view(&self) -> View {
//!     let player = player(self.clip).repeats(self.start.get()..self.end.get());
//!     column((
//!         player.picture().grow().on_click(player.play_or_pause()),
//!         player.strip(),
//!         row((
//!             player.play_button(),
//!             text(player.time_text()).number(),
//!             button("Set start").on_click(player.with_time(Self::set_start)),
//!         )),
//!     ))
//! }
//!
//! fn set_start(&self, time: Span) {
//!     self.start.set(time);
//! }
//! ```
//!
//! | You want | Write |
//! |---|---|
//! | the picture with the app's controls | `player(clip)` |
//! | a part of it somewhere else | [`Player::picture`], [`Player::strip`], [`Player::controls`], [`Player::play_button`] |
//! | a look or words that follow its time | [`Player::time`], [`Player::time_text`], [`Player::is_playing`], [`Player::is_between`] |
//! | a timeline of your own | [`range("Time", &player, ..)`](super::range) |
//! | a button that steers it | [`Player::play_or_pause`], [`Player::go_to`], [`Player::step`], [`Player::speed`] |
//! | the time for a handler | [`Player::with_time`] |
//!
//! - **Only the user plays it.** What a view says of it moves and bounds it; nothing starts it but
//!   what a hand does. A pointer that only comes over something starts none either, and
//!   [`Player::go_to`] then shows the clip's picture there without opening the clip.
//! - **One plays at a time.** The one that was started last has the sound; the others stand, the clip
//!   viewer's too.
//! - The volume is the user's, in the app's controls.
//! - `player(clip)` twice in a view is the same player, so a method can return it. For two of one clip
//!   put each in a [`scope`](super::scope).

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::op::Track;
use backspin_contract::view::{Cond, Effect, Kind, Length, LiveValue, Played, PlayerPart, Value};

use super::hands::Does;
use super::live::{Draft, Read, Reading, declare};
use super::rich::Piece;
use super::style::Style;
use super::when::While;
use super::{IntoView, View};
use crate::action::{Action, Hears, Reaction, Work, erase_where, way};
use crate::state::{Bind, Changeable};
use crate::{clips, run};

/// The player of a clip: the picture with the app's controls, or its parts wherever you put them. A clip
/// that is only in a storage plays from there, and the picture says when it waits for it.
#[track_caller]
pub fn player(clip: ClipId) -> Player {
    let length = clips::get(clip).map_or(Span(0), |clip| clip.length);
    let start = Played { clip, length, ..Played::default() };
    let own = declare(format!("player {clip}"), LiveValue::Player(Box::new(start)));
    let key = own.borrow().live.key.clone();
    let whole = View::of(Kind::Player { clip, key: key.clone(), part: PlayerPart::Whole });
    Player { own, key, clip, length, whole }
}

/// What [`player`] gives: the parts a view lays out, a time that looks and words follow, and what a hand
/// does with it.
#[derive(Clone)]
#[must_use = "it is seen where it stands in a view, or a part of it"]
pub struct Player {
    own: Rc<RefCell<Draft>>,
    key: String,
    clip: ClipId,
    length: Span,
    whole: View,
}

impl Player {
    fn say(self, change: impl FnOnce(&mut Played)) -> Self {
        if let LiveValue::Player(own) = &mut self.own.borrow_mut().live.value {
            change(own);
        }
        self
    }

    fn said<R>(&self, read: impl FnOnce(&Played) -> R) -> Option<R> {
        match &self.own.borrow().live.value {
            LiveValue::Player(own) => Some(read(own)),
            _ => None,
        }
    }

    // What it does.

    /// Where it stands at first. Another time than before brings it there, so a handler moves it by a
    /// [`State`](crate::State).
    pub fn starts_at(self, time: Span) -> Self {
        self.say(|own| own.at = time.max(Span(0)))
    }

    /// It plays this part again and again: `.repeats(self.start.get()..self.end.get())`. The user can
    /// go to a place beyond it all the same, and playing begins at its start then.
    pub fn repeats(self, part: impl Into<Option<Range<Span>>>) -> Self {
        let part = part.into().map(|part| [part.start.max(Span(0)), part.end]);
        self.say(|own| own.repeats = part.filter(|[start, end]| start < end))
    }

    /// Only these tracks of its sound are heard, as [`Video::tracks`](crate::media::Video::tracks)
    /// keeps them.
    pub fn tracks(self, tracks: &[Track]) -> Self {
        self.say(|own| own.tracks = Some(tracks.to_vec()))
    }

    /// Hears when playing comes to one of these times, and which one it is:
    /// `fn enter_scene(&self, index: usize)`. What the user goes over by hand does not count.
    #[track_caller]
    pub fn on_reach<T: 'static, M: 'static>(
        self,
        times: impl IntoIterator<Item = Span>,
        reaction: impl Hears<T, usize, M>,
    ) -> Self {
        let mut times: Vec<_> = times.into_iter().collect();
        if times.len() > Played::REACHES {
            crate::warn(format!("a player tells of the first {} times", Played::REACHES));
            times.truncate(Played::REACHES);
        }
        let told = erase_where(|value| matches!(value, Value::Index(_)), reaction);
        self.own.borrow_mut().on_reach = Some(told);
        self.say(|own| own.reaches = times)
    }

    /// Hears where the picture stands still after the user paused it, took it a picture further or
    /// let go of the timeline: `fn show_scene_at(&self, time: Span)`.
    #[track_caller]
    pub fn on_settle<T: 'static, M: 'static>(self, reaction: impl Hears<T, Span, M>) -> Self {
        let told = erase_where(|value| matches!(value, Value::Number(_)), reaction);
        self.own.borrow_mut().handler = Some(told);
        self.say(|own| own.tells_rest = true)
    }

    // What of it is seen.

    #[track_caller]
    fn part(&self, part: PlayerPart) -> View {
        View::of(Kind::Player { clip: self.clip, key: self.key.clone(), part })
    }

    /// The picture alone. A click on it does what you say: `.on_click(player.play_or_pause())`.
    #[track_caller]
    pub fn picture(&self) -> View {
        self.part(PlayerPart::Picture)
    }

    /// The row of the clip's pictures with the playhead, which the user drags. The pictures are as
    /// wide as the strip, and 7 points above and below them are the playhead's.
    #[track_caller]
    pub fn strip(&self) -> View {
        self.part(PlayerPart::Strip)
    }

    /// The app's bar: play, a picture back and on, the time, the speed and the volume.
    #[track_caller]
    pub fn controls(&self) -> View {
        self.part(PlayerPart::Controls)
    }

    /// The round button of the controls.
    #[track_caller]
    pub fn play_button(&self) -> View {
        self.part(PlayerPart::PlayButton)
    }

    /// The whole of it so wide, as [`View::width`].
    pub fn width(self, width: impl Into<Length>) -> View {
        self.whole.width(width)
    }

    /// The whole of it so high, as [`View::height`].
    pub fn height(self, height: impl Into<Length>) -> View {
        self.whole.height(height)
    }

    /// The whole of it in the space left over.
    pub fn grow(self) -> View {
        self.whole.grow()
    }

    // What follows it.

    /// Its time in seconds, for a look: `playhead.at(player.time().over(0.0, 1.0), 0.0)`.
    pub fn time(&self) -> Reading {
        let start = self.said(|own| own.at).unwrap_or_default();
        Reading::new(self.key.clone(), start.secs(), (0.0, self.length.secs()))
    }

    /// Its time as words: `text(player.time_text())` is `0:24`, and with `.decimals(2)` `0:24.15`.
    pub fn time_text(&self) -> Piece {
        self.time().says("{}").in_minutes()
    }

    /// For a `when`: it plays.
    pub fn is_playing(&self) -> While<Style> {
        While::of(Cond::Plays(self.key.clone()))
    }

    /// For a `when`: it is at `start` or after it, and before `end`.
    pub fn is_between(&self, start: Span, end: Span) -> While<Style> {
        self.time().at_least(start.secs()) & self.time().below(end.secs())
    }

    // What a hand does with it.

    /// It plays, and where it plays it stands still.
    pub fn play_or_pause(&self) -> Does {
        Does(Effect::Flip(self.key.clone()))
    }

    /// It plays on from where it stands. Another one that plays makes way for it.
    pub fn play(&self) -> Does {
        Does(Effect::Play(self.key.clone(), true))
    }

    /// It stands still.
    pub fn pause(&self) -> Does {
        Does(Effect::Play(self.key.clone(), false))
    }

    /// It goes there, and plays on if it plays: `(player.go_to(scene.start), player.play())`.
    pub fn go_to(&self, time: Span) -> Does {
        Does(Effect::Set(self.key.clone(), time.secs()))
    }

    /// So many pictures further, or back: `player.step(-1)`. It stands there.
    pub fn step(&self, pictures: i32) -> Does {
        Does(Effect::Step(self.key.clone(), pictures))
    }

    /// How fast it plays: `player.speed(0.5)`. The app takes the nearest speed it has.
    pub fn speed(&self, speed: f32) -> Does {
        Does(Effect::Speed(self.key.clone(), speed))
    }

    /// Hands a handler the time the user sees, on a click, a key or an entry of a menu:
    /// `button("Set start").on_click(player.with_time(Self::set_start))`, with
    /// `fn set_start(&self, time: Span)`.
    pub fn with_time<F>(&self, handler: F) -> WithTime<F> {
        WithTime { key: self.key.clone(), handler }
    }
}

impl IntoView for Player {
    fn into_view(self) -> View {
        self.whole
    }
}

impl IntoView for &Player {
    fn into_view(self) -> View {
        self.whole.clone()
    }
}

/// `range("Time", &player, 0.0..=clip.length.secs())` drags through the clip.
impl Bind<f64> for Player {
    fn bound(&self) -> f64 {
        self.said(|own| own.at.secs()).unwrap_or_default()
    }

    /// The app has it already.
    fn put(&self, _: f64) {}

    fn live(&self) -> Option<String> {
        Some(self.key.clone())
    }
}

impl Changeable<f64> for Player {}

/// See [`Player::with_time`].
#[derive(Clone)]
pub struct WithTime<F> {
    key: String,
    handler: F,
}

impl<T: 'static, A: 'static, M, F: Hears<T, Span, M>> Action<T, A, way::WithTime<M>>
    for WithTime<F>
{
    fn reaction(self) -> Reaction<T, A> {
        let Reaction { work, mut in_app } = self.handler.heard();
        in_app.push(Effect::Says(self.key));
        let bind = |work: Work<T, Span>| -> Work<T, A> {
            // Without it something else than a hand brought it here, and there is no time.
            Box::new(move |this, _| work(this, run::time_sent()?))
        };
        Reaction { work: work.map(bind), in_app }
    }
}

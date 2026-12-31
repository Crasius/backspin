//! A turn of the player ([`turn`]): what the decode thread sent goes to its place, the clock moves on, and
//! whoever drives it hears what to show, when to come again and whether the interface has something new.
//!
//! - **News** ([`Turn::is_news`]). The interface draws again only for what it shows: another state,
//!   another picture while paused, and while playing the position's next mark ([`Marks`]) or, for what
//!   lies over the picture, every picture. It is told once and then not again until it looked
//!   ([`Core::look`]).
//! - **The playhead** ([`Turn::has_moved`]) moves far more often than the page changes, so what follows it
//!   (`super::head`) is drawn anew without the page. A film over the clip has the window draw for each of
//!   its own pictures, the playhead with it. So the playhead asks for nothing where the film's next picture
//!   comes before its own next step ([`goes_along`]), and for itself wherever none does: with a film of few
//!   pictures, one that is late, before its first and after its last.
//! - **What lies over the picture** (a layer of an add-on) is drawn anew without the page too, when the
//!   desktop took a picture that is past another of its times ([`Marks::over`], [`Word`]). The playhead goes
//!   along with that as well, unless the desktop takes none. The page hears where such a layer comes or goes
//!   ([`Marks::turns`]), with that picture too: the position is ahead of it, and a page drawn before it would
//!   find the layer as it was.
//! - **When to come again** ([`Turn::next`]). With the next picture; between two that lie far apart, or
//!   when none comes, with the next mark. While nobody sees the player there are neither, only the end
//!   of the play.

use std::time::Duration;

use bsp_model::time::TimeSpan;

use super::core::{Core, REST};
use super::frames::Chosen;
use super::rest::Rest;
use super::{beside, inbox, rest, transport};
use crate::clock::{repaint_after, span_to_duration};
use crate::state::PlayerState;

/// The shortest wait between two turns while playing. Our guard against a rate of nonsense.
const MIN_INTERVAL: Duration = Duration::from_millis(1);
/// How long after its time a film's picture still counts as coming, in the clip's time. Ours: its thread
/// wakes at that time and has yet to say so.
const LATE: TimeSpan = TimeSpan::from_millis(2);
/// How long the desktop may take for a picture that is due, in the clip's time, before the playhead goes on
/// without it. Ours: a screen of 60 pictures a second has a slot every 17 ms.
const SLOT: TimeSpan = TimeSpan::from_millis(20);

/// What a turn leaves to whoever drives the player.
pub(super) struct Turn {
    /// The picture to show from now on, when it is another one.
    pub(super) picture: Option<Chosen>,
    /// Pictures of the play the decoder worked on since the last turn, and those passed over
    /// (`super::frames`).
    pub(super) decoded: u64,
    pub(super) passed: u64,
    /// When the next turn is due; none until the decode thread or a command asks for one.
    pub(super) next: Option<Duration>,
    /// The interface has something to draw (module doc).
    pub(super) is_news: bool,
    /// Only the playhead moved.
    pub(super) has_moved: bool,
    /// The pictures go, and with [`Rest::Gone`] the one on the screen too.
    pub(super) rest: Rest,
}

/// When the interface draws while a clip plays ([`super::Player::watch`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marks {
    /// The page: whenever the position passes another multiple of this,
    pub every: TimeSpan,
    /// or one of these, in order.
    pub at: Vec<TimeSpan>,
    /// What follows the playhead: whenever it passes another multiple of this. None while nothing does.
    pub head: Option<TimeSpan>,
    /// What lies over the picture: with the first picture from one of these on, in order.
    pub over: Vec<TimeSpan>,
    /// Those of them with which the page draws: something comes there or goes.
    pub turns: Vec<TimeSpan>,
}

impl Marks {
    /// How many of them that the page is drawn for lie up to `at`.
    fn passed(&self, at: TimeSpan) -> (i64, usize) {
        (steps(at, self.every), self.at.partition_point(|mark| *mark <= at))
    }

    /// The next one after `at`.
    fn next(&self, at: TimeSpan) -> TimeSpan {
        let multiple = |step: TimeSpan| {
            let step = step.as_hns().max(1);
            TimeSpan::from_hns((at.as_hns() / step + 1).saturating_mul(step))
        };
        let own = self.at.get(self.at.partition_point(|mark| *mark <= at)).copied();
        let all = own.into_iter().chain(self.head.map(multiple));
        all.fold(multiple(self.every), TimeSpan::min)
    }

    /// When the player is moved on after `at`, where its next picture comes at `picture`: one that comes within
    /// a step of the playhead brings the mark along. Without a playhead the page waits for no picture.
    fn due(&self, at: TimeSpan, picture: TimeSpan) -> TimeSpan {
        let next = self.next(at);
        if picture > next + self.head.unwrap_or(TimeSpan::ZERO) { next } else { picture }
    }
}

/// What the interface shows of the player, as far as it draws anew when that changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Glance {
    state: PlayerState,
    is_held: bool,
    picture: Option<usize>,
    mark: Option<(i64, usize)>,
}

/// What the window has to do for a picture the desktop took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Word {
    /// The page has to be drawn.
    News,
    /// Only what moves on it by itself.
    Moves,
    Nothing,
}

/// What the interface knows of the player, and what it wants to know (module doc).
#[derive(Debug, Default)]
pub(super) struct News {
    /// None: it draws with every picture.
    pub(super) marks: Option<Marks>,
    seen: Glance,
    /// Where the clip was then.
    seen_at: TimeSpan,
    /// Where the playhead was drawn last, in steps.
    head: Option<i64>,
    /// The clip's time of the next picture of a film over it, which has the playhead drawn too.
    film: Option<TimeSpan>,
    /// The time of the picture with which what lies over it was drawn last.
    over: Option<TimeSpan>,
    /// It was told of something newer than `seen`.
    is_told: bool,
}

impl News {
    /// The interface looked and saw `seen` with the clip at `at`, and drew the playhead at `head`, and what lies
    /// over the picture with the one of `over`.
    pub(super) fn look(
        &mut self,
        (seen, at): (Glance, TimeSpan),
        head: Option<i64>,
        over: Option<TimeSpan>,
    ) {
        (self.seen, self.seen_at, self.is_told, self.over) = (seen, at, false, over);
        self.head = head.or(self.head);
    }

    /// The interface wants to know of these `marks` from now on. What it drew it made of the clip as it saw
    /// it, so other marks alone are nothing new to it.
    pub(super) fn watch(&mut self, marks: Option<Marks>) {
        if self.marks == marks {
            return;
        }
        if let (Some(marks), Some(passed)) = (&marks, &mut self.seen.mark) {
            *passed = marks.passed(self.seen_at);
        }
        self.marks = marks;
    }

    /// Whether another of the `times` lies between the picture with which what lies over it was drawn last and
    /// that of `shown`.
    fn is_past(&self, times: impl Fn(&Marks) -> &[TimeSpan], shown: TimeSpan) -> bool {
        let Some((marks, before)) = self.marks.as_ref().zip(self.over) else { return false };
        let passed = |at| times(marks).partition_point(|mark| *mark <= at);
        passed(before) != passed(shown)
    }

    /// A picture of a film is about to be drawn, with the playhead at `head`. The film's next one comes
    /// at `next`, if one does.
    pub(super) fn draw_with_film(&mut self, head: Option<i64>, next: Option<TimeSpan>) {
        (self.head, self.film) = (head.or(self.head), next);
    }

    /// Whether `now` is new to it, and it was not told of anything yet.
    pub(super) fn is_new(&self, now: Glance) -> bool {
        !self.is_told && now != self.seen
    }

    /// Whether it has to be told of `now`.
    pub(super) fn tell(&mut self, now: Glance) -> bool {
        let is_news = self.is_new(now);
        self.is_told |= is_news;
        is_news
    }

    /// Whether the playhead has to be drawn at `head`.
    fn moves(&mut self, head: Option<i64>) -> bool {
        head.is_some() && std::mem::replace(&mut self.head, head) != head
    }
}

impl Glance {
    pub(super) fn of(core: &Core) -> Self {
        let (picture, mark) = match marks(core) {
            // Its first picture counts, whatever the marks.
            Some(marks) => (core.frames.accepted().map(|_| 0), Some(marks.passed(core.position()))),
            None => (core.frames.accepted(), None),
        };
        Self { state: core.state, is_held: core.held.is_some(), picture, mark }
    }
}

/// Where the playhead of a clip that plays stands, in steps.
pub(super) fn head(core: &Core) -> Option<i64> {
    let step = marks(core)?.head?;
    Some(steps(core.position(), step))
}

/// The marks of a clip that plays.
fn marks(core: &Core) -> Option<&Marks> {
    core.news.marks.as_ref().filter(|_| core.state == PlayerState::Playing)
}

/// The desktop took a picture: what the window has to do for it.
pub(super) fn took(core: &mut Core) -> Word {
    if core.news.tell(Glance::of(core)) {
        return Word::News;
    }
    let (Some(shown), Some(_)) = (core.shown(), marks(core)) else { return Word::Nothing };
    if !core.news.is_past(|marks| &marks.over, shown.at) {
        return Word::Nothing;
    }
    let is_turn = core.news.is_past(|marks| &marks.turns, shown.at);
    core.news.over = Some(shown.at);
    core.news.head = head(core);
    if is_turn { Word::News } else { Word::Moves }
}

/// The clip's time at which a picture has what lies over it drawn, and the playhead with that: the one on its
/// way to the desktop, else the next.
fn next_over(core: &Core) -> Option<TimeSpan> {
    let is_past = |at: &TimeSpan| core.news.is_past(|marks| &marks.over, *at);
    let (video, accepted) = (core.video()?, core.frames.accepted());
    let on_its_way = core.frames.chosen().filter(|own| accepted != Some(*own));
    if on_its_way.and_then(|own| video.time(own)).as_ref().is_some_and(is_past) {
        // By the first one it waits for: each that comes due in the meantime takes the place of the one before.
        let (at, first) = (core.position(), accepted.and_then(|own| video.time(own + 1)));
        return first.filter(|first| at < *first + SLOT).map(|_| at);
    }
    core.frames.upcoming().filter(is_past)
}

/// Whether the playhead is drawn before it moves a step further anyway: with a film's next picture, or with a
/// layer that changes with the clip's (module doc).
fn goes_along(core: &Core) -> bool {
    let Some(step) = marks(core).and_then(|marks| marks.head) else { return false };
    let at = core.position();
    core.news.film.into_iter().chain(next_over(core)).any(|next| {
        let latest = next + LATE;
        at < latest && steps(at, step) == steps(latest, step)
    })
}

/// How many times `step` goes into `at`.
fn steps(at: TimeSpan, step: TimeSpan) -> i64 {
    at.as_hns() / step.as_hns().max(1)
}

/// Takes what the decode thread sent and moves the clock on.
pub(super) fn turn(core: &mut Core) -> Turn {
    rest::follow(core);
    if let Some(decode) = &core.decode {
        // From here on a played frame rings, until one waits in the queue again (below): none is
        // sent between the last look into the channel and the sleep that follows this turn.
        decode.progress().set_hungry(true);
    }
    let received = inbox::receive(core);
    let now = core.env.clock.now();
    if core.tries_at.is_some_and(|at| at <= now) {
        rest::come_back(core);
    }
    let released = transport::release(core);
    let consumed = core.state == PlayerState::Playing && inbox::advance(core);
    rest_scrub(core);
    if let Some(decode) = &core.decode {
        decode.progress().set_hungry(core.frames.upcoming().is_none());
        if received || released || consumed {
            decode.unpark();
        }
    }
    // After the read of the clock and the sound: the null output's take never meets it.
    #[cfg(feature = "test-support")]
    if let Some(audio) = &core.audio {
        audio.null_look(&core.env.wake);
    }
    beside::tell(core);
    let is_news = core.news.tell(Glance::of(core));
    let head = head(core);
    let has_moved = !goes_along(core) && core.news.moves(head) && !is_news;
    Turn {
        picture: core.frames.take_upload(),
        decoded: core.decode.as_ref().map_or(0, |decode| decode.progress().take_decoded()),
        passed: core.frames.take_passed(),
        next: next_turn(core),
        is_news,
        has_moved,
        rest: core.rest,
    }
}

/// Asks for the exact frame once a scrub rested.
fn rest_scrub(core: &mut Core) {
    let now = core.env.clock.now();
    let Some(scrub) = core.scrub.take_if(|scrub| now.since(scrub.since) >= REST) else { return };
    if let Some(video) = core.paused_video() {
        core.request(scrub.at, true, &video);
    }
}

/// How long nothing changes by itself; none for as long as nobody asks.
pub(super) fn next_turn(core: &Core) -> Option<Duration> {
    let left = |at| span_to_duration(at - core.env.clock.now()).max(MIN_INTERVAL);
    core.tries_at.map(left).into_iter().chain(next_change(core)).min()
}

fn next_change(core: &Core) -> Option<Duration> {
    if let Some(scrub) = core.scrub {
        let left = REST - core.env.clock.now().since(scrub.since);
        return Some(span_to_duration(left).max(MIN_INTERVAL));
    }
    // A play that waits for its first picture: the decode thread rings with it.
    if core.state != PlayerState::Playing || core.held.is_some() {
        return None;
    }
    let (position, pace) = (core.position(), (core.rate, core.speed));
    if core.rate.is_backward() {
        // Unseen, only the start matters, which lies as far away as a play's end.
        let to_start = || repaint_after(Some(position), TimeSpan::ZERO, pace, Duration::MAX);
        return Some(if core.is_unseen { to_start() } else { interval(core) });
    }
    let end = core.stop_at.map_or(core.duration(), |stop| stop.min(core.duration()));
    let upcoming = core.frames.upcoming().unwrap_or(end).min(end);
    let due = match marks(core) {
        _ if core.is_unseen => end,
        Some(marks) => marks.due(position, upcoming),
        None => upcoming,
    };
    Some(repaint_after(Some(due), position, pace, Duration::MAX))
}

/// The time between two of the clip's frames at the rate and speed it plays at.
pub(super) fn interval(core: &Core) -> Duration {
    let clip = core.clip.as_ref();
    let frame = clip.map_or(TimeSpan::ZERO, |clip| clip.frame_rate.frame_duration());
    // Percent of real time, at least the slowest speed's.
    let pace = u32::try_from(core.rate.times().unsigned_abs()).unwrap_or(1).max(1)
        * u32::from(core.speed.percent()).max(1);
    (span_to_duration(frame) * 100 / pace).max(MIN_INTERVAL)
}

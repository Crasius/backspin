//! What the thread of a video over a clip does next ([`Follower::turn`]), without a card and without a clock.
//!
//! - **Ahead.** Two pictures wait decoded while the clip plays forward ([`AHEAD`]), and the first one of a film
//!   that has yet to come from [`EARLY`] on.
//! - **Too slow for the clip**, it finishes the picture it is at and goes on with the one of then, from the
//!   next keyframe if the clip passed one. So it moves on, however slow.
//! - **Nothing shows** before the film's first picture and after its last, while the clip shows none, and from a
//!   failure on until the clip jumps. The last picture never stays where there is none. While nobody sees the
//!   window everything stays as it is.

use std::collections::VecDeque;
use std::time::Duration;

use bsp_model::time::TimeSpan;

use super::Course;
use crate::state::FailReason;

/// The pictures decoded ahead. Ours: the card is asked for one at a time, and one that is late does not show.
const AHEAD: usize = 2;
/// How long before its first picture is due a film opens its decoder, in real time. Ours: far longer than an
/// open and a run from a keyframe take.
const EARLY: Duration = Duration::from_secs(1);
/// The shortest sleep: a time that lies between two ticks of the film must not keep its thread awake.
const LEAST: Duration = Duration::from_millis(1);
/// The shortest time there is.
const MOMENT: TimeSpan = TimeSpan::from_hns(1);

/// Where a film's pictures come from, by their numbers; times are the film's own.
pub(super) trait Source {
    type Shot;
    /// The picture that shows `at` this time.
    fn shown_at(&self, at: TimeSpan) -> Option<usize>;
    /// When picture `index` shows, from its first moment to the one after its last.
    fn lasts(&self, index: usize) -> (TimeSpan, TimeSpan);
    /// When the first picture shows and the last one ends.
    fn runs(&self) -> (TimeSpan, TimeSpan);
    /// The keyframe picture `index` is decoded from.
    fn keyframe(&self, index: usize) -> Option<usize>;
    /// Decodes the next sample on the way to picture `target`: the picture, when it was that one.
    fn step(&mut self, target: usize) -> Result<Option<Self::Shot>, FailReason>;
    /// Lets go of the decoder.
    fn rest(&mut self);
}

/// What the thread does next.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next<P> {
    /// The picture shows from now on.
    Show(P),
    /// Nothing does.
    Clear,
    /// Nothing does, and why.
    Fail(FailReason),
    /// Something was decoded: look again where the clip is.
    Again,
    /// Nothing to do for this long, or until the clip takes another course.
    Rest(Option<Duration>),
}

fn rest_until<P>(then: TimeSpan, course: &Course) -> Next<P> {
    Next::Rest(course.until(then).map(|left| left.max(LEAST)))
}

/// The film on its way behind the clip (module doc).
pub(super) struct Follower<S: Source> {
    source: S,
    /// The clip's time at which the film begins.
    start: TimeSpan,
    /// From when to when it shows, as the clip counts.
    span: [TimeSpan; 2],
    /// The picture on the screen.
    shown: Option<usize>,
    /// Those after it.
    ready: VecDeque<(usize, S::Shot)>,
    /// The picture under way that is due already, and the jump it is for.
    aim: Option<(u64, usize)>,
    /// The jump after which it failed.
    failed: Option<u64>,
}

impl<S: Source> Follower<S> {
    /// `shown` as the clip counts; without, as long as the film has pictures.
    pub(super) fn new(source: S, start: TimeSpan, shown: Option<[TimeSpan; 2]>) -> Self {
        let (first, end) = source.runs();
        let [mut from, mut to] = [start + first, start + end];
        if let Some(shown) = shown {
            (from, to) = (from.max(shown[0]), to.min(shown[1]));
        }
        let ready = VecDeque::with_capacity(AHEAD);
        Self { source, start, span: [from, to], shown: None, ready, aim: None, failed: None }
    }

    pub(super) fn turn(&mut self, course: &Course) -> Next<S::Shot> {
        if course.is_dark {
            self.source.rest();
            self.failed = None;
            return if self.forget() { Next::Clear } else { Next::Rest(None) };
        }
        if course.is_unseen || self.failed == Some(course.jump) {
            return Next::Rest(None);
        }
        self.failed = None;
        self.follow(course).unwrap_or_else(|why| {
            self.failed = Some(course.jump);
            self.forget();
            Next::Fail(why)
        })
    }

    /// The clip's time at which another picture takes the place of the one that shows, for a clip that plays
    /// forward; none after the film's last.
    pub(super) fn next_at(&self, course: &Course) -> Option<TimeSpan> {
        let next = self.shown.filter(|_| course.pace > 0)? + 1;
        self.is_part(next).then(|| self.start + self.source.lasts(next).0)
    }

    /// Lets go of what shows and what was to come; whether something showed.
    fn forget(&mut self) -> bool {
        self.ready.clear();
        self.aim = None;
        self.shown.take().is_some()
    }

    fn follow(&mut self, course: &Course) -> Result<Next<S::Shot>, FailReason> {
        let Some(wanted) = self.picture_at(course.at) else {
            // What waits for a film that has yet to come stays.
            return if self.shown.is_some() && self.forget() {
                Ok(Next::Clear)
            } else {
                self.come(course)
            };
        };
        let goal = self.goal(wanted, course);
        if self.shown != Some(goal) {
            while self.ready.front().is_some_and(|(index, _)| *index != goal) {
                self.ready.pop_front();
            }
            self.aim = Some((course.jump, goal));
            let made = match self.ready.pop_front() {
                Some((_, shot)) => Some(shot),
                None => self.source.step(goal)?,
            };
            let Some(shot) = made else { return Ok(Next::Again) };
            (self.shown, self.aim) = (Some(goal), None);
            return Ok(Next::Show(shot));
        }
        self.aim = None;
        if course.pace > 0 && self.ready.len() < AHEAD {
            let next = self.ready.back().map_or(wanted, |(index, _)| *index) + 1;
            if self.is_part(next) {
                self.prepare(next)?;
                return Ok(Next::Again);
            }
        }
        Ok(rest_until(self.change_after(wanted, course), course))
    }

    /// The picture of the clip's time `at`.
    fn picture_at(&self, at: TimeSpan) -> Option<usize> {
        let [from, to] = self.span;
        (from..to).contains(&at).then(|| self.source.shown_at(at - self.start)).flatten()
    }

    /// The picture to show next: the one that is `wanted`, or the one under way (module doc, Too slow).
    fn goal(&self, wanted: usize, course: &Course) -> usize {
        let under_way = self.aim.filter(|(jump, _)| *jump == course.jump && course.pace != 0);
        let Some((_, aim)) = under_way else { return wanted };
        // From a keyframe after it, what is wanted now is there sooner.
        let is_passed = self.source.keyframe(wanted).is_some_and(|keyframe| keyframe > aim);
        if is_passed { wanted } else { aim }
    }

    /// Whether picture `index` ever shows.
    fn is_part(&self, index: usize) -> bool {
        let (from, to) = self.source.lasts(index);
        from < to && from + self.start < self.span[1]
    }

    /// When the clip has gone past picture `index`.
    fn change_after(&self, index: usize, course: &Course) -> TimeSpan {
        let (from, to) = self.source.lasts(index);
        let [begins, ends] = self.span;
        if course.pace < 0 {
            (self.start + from).max(begins) - MOMENT
        } else {
            (self.start + to).min(ends)
        }
    }

    /// Decodes on the way to `next`, to wait for its time.
    fn prepare(&mut self, next: usize) -> Result<(), FailReason> {
        if let Some(shot) = self.source.step(next)? {
            self.ready.push_back((next, shot));
        }
        Ok(())
    }

    /// While nothing shows: until the film begins, with its first picture at hand before that.
    fn come(&mut self, course: &Course) -> Result<Next<S::Shot>, FailReason> {
        let [begins, ends] = self.span;
        self.aim = None;
        let is_ahead = course.pace > 0 && begins < ends;
        let Some(left) = course.until(begins).filter(|_| is_ahead) else {
            self.ready.clear();
            // Backward its last picture is the next, and is decoded when it is due.
            return Ok(rest_until(ends - MOMENT, course));
        };
        if let Some(left) = left.checked_sub(EARLY).filter(|left| !left.is_zero()) {
            self.ready.clear();
            return Ok(Next::Rest(Some(left)));
        }
        let first = self.picture_at(begins);
        if let Some(first) = first.filter(|first| !self.is_at_hand(*first)) {
            self.ready.clear();
            self.prepare(first)?;
            return Ok(Next::Again);
        }
        Ok(rest_until(begins, course))
    }

    fn is_at_hand(&self, picture: usize) -> bool {
        self.ready.front().is_some_and(|(index, _)| *index == picture)
    }
}

#[cfg(test)]
#[path = "follower_tests.rs"]
pub(super) mod tests;

//! A number or a place the user turns: by a drag, by the wheel, or by the keys.

use backspin_contract::view::{Behaviour, On, Phase, Value};

use super::acts::{Flow, Goes};
use super::{Act, Event, Taker, turns};
use crate::alive::{Entry, turned};
use crate::stage::Stage;
use crate::view::View;

#[expect(clippy::multiple_inherent_impl, reason = "what the hands do stands in files of its own")]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// The number, or the place, the entry `at` shows now.
    pub(crate) fn turned_to(&self, on: &S::Floor, at: usize) -> Option<[f64; 2]> {
        let Entry { id, what, .. } = self.alive.entry(at)?;
        let (key, theirs) = turned(what.look())?;
        if let Some(own) = self.alive.kept().lives.place(key, self.alive.world.now) {
            return Some(own);
        }
        Some(crate::state::peek(self, on, id, &theirs))
    }

    /// The hand turns the entry `at`.
    pub(super) fn turn(&mut self, on: &S::Floor, at: usize, act: &Act, phase: Phase) {
        let Some(own) = self.alive.entry(at) else { return };
        let Some(before) = self.turned_to(on, at) else { return };
        if phase == Phase::Start {
            self.alive.note(at, |own| own.turn_from = before);
        }
        let from = self.alive.kept().nodes.get(&own.id).map_or(before, |own| own.turn_from);
        let to = if phase == Phase::Cancel {
            Some(from)
        } else {
            let place = self.under.places.get(&at);
            place.and_then(|place| {
                let part = place.of(act.at).1;
                let moved = [act.at.x - act.from.x, act.at.y - act.from.y];
                let hand = turns::Hand { part, moved, is_fine: act.keys.shift };
                turns::to(own.what.look().does.as_deref()?, from, &hand)
            })
        };
        let to = to.unwrap_or(before);
        self.turned(on, at, (before, to), matches!(phase, Phase::End | Phase::Cancel));
    }

    /// The user turned the entry `at` from one place to another; `is_over` when they let go.
    pub(super) fn turned(
        &mut self,
        on: &S::Floor,
        at: usize,
        (before, to): ([f64; 2], [f64; 2]),
        is_over: bool,
    ) {
        let Some(Entry { id, what, .. }) = self.alive.entry(at) else { return };
        let (Some((key, theirs)), Some(does)) = (turned(what.look()), what.look().does.as_deref())
        else {
            return;
        };
        let is_point = matches!(does, Behaviour::Point(_));
        let is_told_at_the_end = match does {
            Behaviour::Range(own) => own.is_told_at_the_end,
            Behaviour::Point(own) => own.is_told_at_the_end,
            Behaviour::Press
            | Behaviour::Toggle { .. }
            | Behaviour::Pick { .. }
            | Behaviour::Walk { .. } => false,
        };
        if before.map(f64::to_bits) != to.map(f64::to_bits) {
            let has_live = self.alive.kept().lives.place(key, 0.0).is_some();
            if has_live {
                let told = self.alive.kept().lives.turned(key, to, self.alive.world.now);
                if let Some(told) = told {
                    self.tell(told);
                }
            } else {
                self.changed(on, id, (&theirs, to));
                self.alive.note(at, |own| own.turned = Some(to));
            }
            let value = if is_point { Value::Point(to) } else { Value::Number(to[0]) };
            let (action, answers) = (what.action(On::Change), self.answers);
            let mut kept = self.alive.kept();
            let is_same = kept.flow.as_ref().is_some_and(|own| own.who == id);
            let sent_at = kept.flow.as_ref().filter(|_| is_same).map(|own| own.sent_at);
            // The first change is told at once.
            let sent_at = sent_at.unwrap_or(answers.wrapping_sub(1));
            let what = Goes::Turn(value);
            kept.flow = Some(Flow { who: id, action, sent_at, is_new: true, what });
        }
        let last = {
            let mut kept = self.alive.kept();
            let is_same = kept.flow.as_ref().is_some_and(|own| own.who == id);
            match &mut kept.flow {
                Some(flow) if is_same && is_over => {
                    let last = flow.is_new.then(|| flow.action.zip(Some(flow.says(Phase::End))));
                    kept.flow = None;
                    last.flatten()
                }
                Some(flow) if is_same && is_told_at_the_end => {
                    // It waits for the end.
                    flow.sent_at = self.answers;
                    None
                }
                _ => None,
            }
        };
        if let Some((action, value)) = last {
            self.stage.send(action, value, false);
        }
    }

    /// The wheel over a number that has the keyboard.
    pub(super) fn wheel(&mut self, on: &S::Floor, events: &[Event], over: &[Taker<'d>]) {
        let Some(focus) = self.under.focus.filter(|at| over.iter().any(|own| own.at == *at)) else {
            return;
        };
        let look = self.alive.entry(focus).map(|own| own.what.look());
        let Some(does @ Behaviour::Range(_)) = look.and_then(|own| own.does.as_deref()) else {
            return;
        };
        for event in events {
            let Event::Turned([_, down], _, keys) = event else { continue };
            let key = if *down < 0.0 { "ArrowUp" } else { "ArrowDown" };
            let Some(before) = self.turned_to(on, focus) else { continue };
            if let Some(to) = turns::by_key(does, before, key, keys.shift) {
                self.turned(on, focus, (before, to), true);
            }
        }
    }
}

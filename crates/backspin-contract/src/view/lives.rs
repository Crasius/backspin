//! The values of a view that live in the app ([`Live`]), as whoever shows the view keeps them: the
//! app, and the stage of an add-on's tests.
//!
//! Time comes in as seconds that only grow. Nothing here waits: [`Lives::tick`] says when it wants
//! to be asked again.

use super::player::Playing;
use super::{Ease, Effect, Live, LiveValue, Played, PlayerNow, Steer, Value};

/// What the add-on hears of a value the user changed: the number of its action, and the value.
pub type Heard = (u32, Value);

/// The values of one view, for as long as it is shown.
///
/// **Bound**: one for each the view names; what it names no more is gone.
#[derive(Clone, Debug, Default)]
pub struct Lives {
    all: Vec<Held>,
    /// What the players that somebody shows have to do, one after the other.
    orders: Vec<(String, Steer)>,
    /// The user wants less motion: a clock is seen at its end while its time goes by.
    is_still: bool,
}

#[derive(Clone, Debug)]
struct Held {
    live: Live,
    /// What it is, or where it goes to; the second one is how far down a pointer is.
    at: [f64; 2],
    /// It is on its way there from this since then.
    from: Option<([f64; 2], f64)>,
    /// A clock: whether it runs, and since when it does from `at`.
    runs_since: Option<f64>,
    /// What the user made of it and the add-on has not said since: one of these in a new view is an
    /// echo, and the user is further by now.
    sent: Vec<[f64; 2]>,
    /// A player, which has a time of its own.
    player: Option<Playing>,
}

/// The most of [`Held::sent`] that are remembered; an echo of an older one counts as the add-on's
/// own word.
const MOST: usize = 256;

impl Held {
    fn new(live: &Live, now: f64) -> Self {
        let (at, runs) = match &live.value {
            LiveValue::Flag(is_on) => ([f64::from(u8::from(*is_on)), 0.0], false),
            LiveValue::Number(at) => ([*at, 0.0], false),
            LiveValue::Place(at) => (*at, false),
            LiveValue::Clock { at, is_running, .. } => ([f64::from(*at), 0.0], *is_running),
            LiveValue::Pointer { .. } | LiveValue::Player(_) => ([0.0; 2], false),
        };
        let player = match &live.value {
            LiveValue::Player(own) => Some(Playing::new(own)),
            _ => None,
        };
        let runs_since = runs.then_some(now);
        Self { live: live.clone(), at, from: None, runs_since, sent: Vec::new(), player }
    }

    const fn played(&self) -> Option<(&Played, &Playing)> {
        match (&self.live.value, &self.player) {
            (LiveValue::Player(own), Some(player)) => Some((own, player)),
            _ => None,
        }
    }

    const fn played_mut(&mut self) -> Option<(&Played, &mut Playing)> {
        match (&self.live.value, &mut self.player) {
            (LiveValue::Player(own), Some(player)) => Some((own, player)),
            _ => None,
        }
    }

    fn length(&self) -> Option<(f64, bool)> {
        let LiveValue::Clock { ms, repeats, .. } = self.live.value else { return None };
        Some((f64::from(ms.max(1)) / 1000.0, repeats))
    }

    /// Where a clock is, and in so many seconds it is at its end; `None` for one that has none or
    /// stands.
    fn clock(&self, now: f64) -> Option<(f64, Option<f64>)> {
        let (length, repeats) = self.length()?;
        let Some(since) = self.runs_since else { return Some((self.at[0], None)) };
        let at = self.at[0] + (now - since) / length;
        Some(if repeats {
            (at.rem_euclid(1.0), None)
        } else {
            (at.min(1.0), Some((1.0 - at).max(0.0) * length))
        })
    }

    /// What is seen of it: of a clock without motion the end it goes to.
    fn seen(&self, now: f64, is_still: bool) -> [f64; 2] {
        let is_on_its_way = is_still && self.clock(now).is_some_and(|(_, left)| left.is_some());
        if is_on_its_way { [1.0, 0.0] } else { self.now(now) }
    }

    fn now(&self, now: f64) -> [f64; 2] {
        if let Some((at, _)) = self.clock(now) {
            return [at, 0.0];
        }
        if let Some((own, player)) = self.played() {
            return [player.at(own, now), 0.0];
        }
        let Some(((from, since), ease)) = self.from.zip(self.live.ease) else { return self.at };
        let part = f64::from(share(ease, now - since));
        std::array::from_fn(|axis| from[axis] + (self.at[axis] - from[axis]) * part)
    }

    /// Goes to `to`, in the time its ease takes.
    fn go(&mut self, to: [f64; 2], now: f64) {
        if let Some(runs) = self.runs_since.as_mut() {
            *runs = now;
        } else if self.live.ease.is_some() {
            self.from = Some((self.now(now), now));
        }
        self.at = to;
    }

    /// Whether the add-on says again what the user made of it earlier.
    fn is_echo(&mut self, said: [f64; 2]) -> bool {
        let same = self.sent.iter().position(|own| own.map(f64::to_bits) == said.map(f64::to_bits));
        match same {
            Some(at) => drop(self.sent.drain(..=at)),
            None => self.sent.clear(),
        }
        same.is_some()
    }

    /// The user made this of it.
    fn heard(&mut self) -> Option<Heard> {
        if self.sent.len() == MOST {
            self.sent.remove(0);
        }
        self.sent.push(self.at);
        let value = match self.live.value {
            LiveValue::Flag(_) => Value::Bool(self.at[0] != 0.0),
            LiveValue::Place(_) => Value::Point(self.at),
            _ => Value::Number(self.at[0]),
        };
        Some((self.live.action?, value))
    }
}

/// How far a change is that began so many seconds ago.
fn share(Ease { ms, curve }: Ease, seconds: f64) -> f32 {
    if ms == 0 || seconds * 1000.0 >= f64::from(ms) {
        return 1.0;
    }
    #[expect(clippy::cast_possible_truncation, reason = "a share of a moment")]
    let part = (seconds * 1000.0 / f64::from(ms)) as f32;
    curve.at(part)
}

/// How a change goes on, for looks too: its share at `seconds` after its start, and whether it is
/// still on its way.
pub fn eased(ease: Ease, seconds: f64) -> (f32, bool) {
    let is_under_way = seconds * 1000.0 < f64::from(ease.ms);
    (share(ease, seconds), is_under_way)
}

/// What [`Lives::tick`] found.
#[derive(Debug, Default, PartialEq)]
pub struct Ticked {
    /// What time itself brought: clocks that came to their end, and what players tell of. The user did
    /// nothing for it.
    pub heard: Vec<Heard>,
    /// Something moves: draw the next frame.
    pub is_moving: bool,
    /// Nothing moves, and in so many seconds a clock is at its end.
    pub due: Option<f64>,
}

impl Lives {
    /// The view says what it has. Another start than before takes the place of what the user made
    /// of a value; the same one again changes nothing.
    pub fn follow(&mut self, said: &[Live], now: f64) {
        if said.is_empty() && self.all.is_empty() {
            return;
        }
        let mut before = std::mem::take(&mut self.all);
        let mut orders = Vec::new();
        self.all = said
            .iter()
            .map(|live| {
                let kept = before.iter().position(|own| own.live.key == live.key);
                let Some(mut own) = kept.map(|at| before.swap_remove(at)) else {
                    return Held::new(live, now);
                };
                let is_same = own.live.value == live.value;
                let shown = own.now(now)[0];
                let before = std::mem::replace(&mut own.live, live.clone());
                if !is_same {
                    let new = Held::new(live, now);
                    match live.value {
                        LiveValue::Pointer { .. } => {}
                        // It stands, or goes on from where it is, unless it is another clock.
                        LiveValue::Clock { is_running, at, .. } => {
                            own.at[0] = if at == 0.0 { shown } else { f64::from(at) };
                            own.runs_since = is_running.then_some(now);
                        }
                        LiveValue::Flag(_) | LiveValue::Number(_) | LiveValue::Place(_) => {
                            if !own.is_echo(new.at) {
                                own.go(new.at, now);
                            }
                        }
                        LiveValue::Player(ref said) => match (&before.value, &mut own.player) {
                            (LiveValue::Player(before), Some(player))
                                if before.clip == said.clip =>
                            {
                                let order = player.follow(before, said, now);
                                orders.extend(order.map(|to| (live.key.clone(), to)));
                            }
                            _ => own = new,
                        },
                    }
                }
                own
            })
            .collect();
        self.orders.append(&mut orders);
    }

    fn find(&mut self, key: &str) -> Option<&mut Held> {
        self.all.iter_mut().find(|own| own.live.key == key)
    }

    /// What the value of this name is, across and down for a pointer. The second number of a player is 1
    /// while it plays.
    #[expect(clippy::cast_possible_truncation, reason = "a look is drawn with these")]
    pub fn get(&self, key: &str, now: f64) -> Option<[f32; 2]> {
        let own = self.all.iter().find(|own| own.live.key == key)?;
        let [across, down] = own.seen(now, self.is_still).map(|own| own as f32);
        let plays = own.played().map(|(_, player)| f32::from(u8::from(player.is_playing())));
        Some([across, plays.unwrap_or(down)])
    }

    /// The same, as exactly as it is kept.
    pub fn place(&self, key: &str, now: f64) -> Option<[f64; 2]> {
        let own = self.all.iter().find(|own| own.live.key == key)?;
        Some(own.seen(now, self.is_still))
    }

    /// What the number of this name is.
    pub fn number(&self, key: &str, now: f64) -> Option<f64> {
        let own = self.all.iter().find(|own| own.live.key == key)?;
        Some(own.seen(now, self.is_still)[0])
    }

    /// The same for a hand that presses nothing ([`super::Gesture::is_press`]): it stops a player and starts
    /// none, and takes one to a time only in passing ([`Steer::Pass`]). It steps through no pictures: how far
    /// that goes is known only of an open clip.
    pub fn does_in_passing(&mut self, effect: &Effect, now: f64) -> Option<Heard> {
        let is_player = |key: &str| self.players().any(|(own, _)| own == key);
        match effect {
            Effect::Play(key, true) | Effect::Step(key, _) if is_player(key) => None,
            Effect::Set(key, to) if is_player(key) => {
                self.steer(key, Steer::Pass(*to), now);
                None
            }
            Effect::Flip(key) if is_player(key) => {
                self.does(&Effect::Play(key.clone(), false), now)
            }
            _ => self.does(effect, now),
        }
    }

    /// Does it, and says what the add-on hears of it.
    pub fn does(&mut self, effect: &Effect, now: f64) -> Option<Heard> {
        let (key, steer) = match effect {
            Effect::Flip(key) => (key, Steer::PlayOrPause),
            Effect::Set(key, to) => (key, Steer::GoTo(*to)),
            Effect::Play(key, is_on) => (key, Steer::Play(*is_on)),
            Effect::Step(key, pictures) => (key, Steer::Step(*pictures)),
            Effect::Speed(key, speed) => (key, Steer::Speed(*speed)),
            Effect::Says(_) => return None,
        };
        if self.steer(key, steer, now) {
            return None;
        }
        let to = match effect {
            Effect::Flip(_) => None,
            Effect::Set(_, to) => Some(*to),
            _ => return None,
        };
        let own = self.find(key)?;
        let before = own.at[0];
        if own.length().is_some() {
            if let Some(to) = to {
                own.go([to, 0.0], now);
            } else {
                own.at[0] = own.now(now)[0];
                own.runs_since = own.runs_since.is_none().then_some(now);
            }
            return None;
        }
        own.go([to.unwrap_or(if before == 0.0 { 1.0 } else { 0.0 }), own.at[1]], now);
        if own.at[0].to_bits() == before.to_bits() { None } else { own.heard() }
    }

    /// The user turned the number of this name; it is there at once. A clock goes on from there, and
    /// says nothing: what it says is that it came to its end.
    pub fn turned(&mut self, key: &str, to: [f64; 2], now: f64) -> Option<Heard> {
        if self.steer(key, Steer::Drag(to[0]), now) {
            return None;
        }
        let own = self.find(key)?;
        (own.at, own.from) = (to, None);
        if own.length().is_some() {
            own.runs_since = own.runs_since.map(|_| now);
            return None;
        }
        own.heard()
    }

    /// Has the player of this name do it, as the app's own controls do; whether there is one. The others
    /// make way for one that plays.
    pub fn steer(&mut self, key: &str, to: Steer, now: f64) -> bool {
        let Some((own, player)) = self.find(key).and_then(Held::played_mut) else { return false };
        let order = player.steer(own, to, now);
        let is_playing = player.is_playing();
        self.orders.extend(order.map(|to| (key.to_owned(), to)));
        if is_playing {
            for other in self.all.iter_mut().filter(|own| own.live.key != key) {
                if let Some((own, player)) = other.played_mut() {
                    player.gives_way(own, now);
                }
            }
        }
        true
    }

    /// The players of the view, by their names.
    pub fn players(&self) -> impl Iterator<Item = (&str, &Played)> {
        self.all.iter().filter_map(|own| Some((own.live.key.as_str(), own.played()?.0)))
    }

    /// What the view says of the player of this name, and how it is now.
    pub fn player(&self, key: &str, now: f64) -> Option<(&Played, PlayerNow)> {
        let own = self.all.iter().find(|own| own.live.key == key)?;
        own.played().map(|(own, player)| (own, player.now(own, now)))
    }

    /// Somebody shows the player of this name, and in this frame it is there. From then on it goes
    /// by what they say of it, and [`Lives::orders`] is theirs to do.
    pub fn stands(&mut self, key: &str, now: PlayerNow) {
        if let Some((own, player)) = self.find(key).and_then(Held::played_mut) {
            player.stands(own, now);
        }
    }

    /// What the players that somebody shows have to do, by their names, in the order it was said.
    pub fn orders(&mut self) -> Vec<(String, Steer)> {
        std::mem::take(&mut self.orders)
    }

    /// What the add-on hears in place of what the hand brings, when one of `effects` says so. To ask
    /// before they are done: it is the time the user saw.
    pub fn says(&self, effects: &[Effect], now: f64) -> Option<Value> {
        effects.iter().find_map(|own| match own {
            Effect::Says(key) => Some(Value::Number(self.number(key, now)?)),
            _ => None,
        })
    }

    /// The pointer is over the group of this name, at these shares of it. Returns whether that is
    /// somewhere else.
    pub fn point(&mut self, group: &str, at: [f32; 2]) -> bool {
        let mut is_new = false;
        for own in &mut self.all {
            let LiveValue::Pointer { over, stops } = &own.live.value else { continue };
            if over != group {
                continue;
            }
            let near = |own: &&f32| (**own - at[0]).abs();
            let across = stops.iter().min_by(|a, b| near(a).total_cmp(&near(b)));
            let at = [across.copied().unwrap_or(at[0]), at[1]].map(f64::from);
            is_new |= own.at.map(f64::to_bits) != at.map(f64::to_bits);
            own.at = at;
        }
        is_new
    }

    /// The arrows walk the stops of a pointer over the group of this name: so many further.
    pub fn step(&mut self, group: &str, by: isize) -> bool {
        let mut is_new = false;
        for own in &mut self.all {
            let LiveValue::Pointer { over, stops } = &own.live.value else { continue };
            if over != group || stops.is_empty() {
                continue;
            }
            let here = stops.iter().position(|stop| f64::from(*stop) >= own.at[0]);
            let next = here.unwrap_or(stops.len() - 1).saturating_add_signed(by);
            let next = f64::from(stops[next.min(stops.len() - 1)]);
            is_new |= own.at[0].to_bits() != next.to_bits();
            own.at[0] = next;
        }
        is_new
    }

    /// How far across the pointer over the group of this name stands, for one that has stops.
    #[expect(clippy::cast_possible_truncation, reason = "a share is no finer than this")]
    pub fn stop(&self, group: &str, now: f64) -> Option<f32> {
        let own = self.all.iter().find(|own| {
            let LiveValue::Pointer { over, stops } = &own.live.value else { return false };
            over == group && !stops.is_empty()
        })?;
        Some(own.now(now)[0] as f32)
    }

    /// Lets time pass, once a frame.
    pub fn tick(&mut self, now: f64) -> Ticked {
        let mut ticked = Ticked::default();
        for own in &mut self.all {
            let action = own.live.action;
            if let Some((said, player)) = own.played_mut() {
                let tells = player.tells(said, now);
                ticked.is_moving |= player.is_moving();
                ticked.heard.extend(tells.into_iter().filter_map(|value| Some((action?, value))));
            } else if let Some((at, left)) = own.clock(now) {
                match left {
                    Some(left) if left <= 0.0 => {
                        (own.at[0], own.runs_since) = (at, None);
                        ticked.heard.extend(own.heard());
                    }
                    Some(left) if self.is_still => {
                        ticked.due = Some(ticked.due.map_or(left, |due| due.min(left)));
                    }
                    _ => ticked.is_moving |= own.runs_since.is_some(),
                }
            } else if let Some(((_, since), ease)) = own.from.zip(own.live.ease) {
                if eased(ease, now - since).1 {
                    ticked.is_moving = true;
                } else {
                    own.from = None;
                }
            }
        }
        ticked
    }

    /// Whether the user wants less motion: then everything is where it goes to, and what repeats
    /// stands where the add-on has it begin. Time goes by all the same, so the end of a clock comes
    /// when it does for everybody.
    pub fn stands_still(&mut self, is_still: bool) {
        self.is_still = is_still;
        if !is_still {
            return;
        }
        for own in &mut self.all {
            own.from = None;
            let LiveValue::Clock { repeats: true, at, .. } = own.live.value else { continue };
            if own.runs_since.take().is_some() {
                own.at[0] = at.into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{ClipId, Span};

    fn live(key: &str, value: LiveValue) -> Live {
        Live { key: key.into(), value, action: Some(1), ease: None }
    }

    fn clock(is_running: bool, repeats: bool) -> LiveValue {
        LiveValue::Clock { ms: 2000, is_running, repeats, at: 0.0 }
    }

    #[test]
    fn what_the_user_made_of_it_stays_until_the_add_on_says_another_start() {
        let mut lives = Lives::default();
        let said = |at| [live("open", LiveValue::Flag(false)), live("gain", LiveValue::Number(at))];
        lives.follow(&said(40.0), 0.0);
        let flipped = lives.does(&Effect::Flip("open".into()), 0.0);
        assert_eq!(flipped, Some((1, Value::Bool(true))));
        assert_eq!(lives.turned("gain", [55.0, 0.0], 0.0), Some((1, Value::Number(55.0))));
        lives.follow(&said(40.0), 1.0);
        assert_eq!((lives.number("open", 1.0), lives.number("gain", 1.0)), (Some(1.0), Some(55.0)));
        lives.follow(&said(10.0), 2.0);
        assert_eq!((lives.number("open", 2.0), lives.number("gain", 2.0)), (Some(1.0), Some(10.0)));
        lives.follow(&said(10.0)[1..], 3.0);
        assert_eq!(lives.number("open", 3.0), None, "nobody names it any more");
        assert_eq!(lives.does(&Effect::Set("gain".into(), 10.0), 3.0), None, "it is that already");
    }

    /// Regression: while the user turned a knob, the add-on's answer to an earlier place took it back.
    #[test]
    fn an_echo_of_an_earlier_change_does_not_undo_a_later_one() {
        let mut lives = Lives::default();
        let said = |lives: &mut Lives, at| {
            lives.follow(&[live("gain", LiveValue::Number(at))], 0.0);
            lives.number("gain", 0.0)
        };
        said(&mut lives, 40.0);
        for at in [41.0, 42.0, 43.0] {
            lives.turned("gain", [at, 0.0], 0.0);
        }
        assert_eq!([41.0, 43.0].map(|at| said(&mut lives, at)), [Some(43.0); 2]);
        assert_eq!(said(&mut lives, 41.0), Some(41.0), "that is no echo any more");
        lives.turned("gain", [90.0, 0.0], 0.0);
        assert_eq!(said(&mut lives, 50.0), Some(50.0), "the add-on's own word");
    }

    #[test]
    fn a_clock_runs_stands_and_says_its_end_once() {
        let mut lives = Lives::default();
        lives.follow(&[live("title", clock(true, false))], 10.0);
        let at = |lives: &Lives, now| lives.number("title", now).unwrap();
        assert_eq!((at(&lives, 10.5), at(&lives, 11.0)), (0.25, 0.5));
        assert_eq!(lives.does(&Effect::Flip("title".into()), 11.0), None);
        assert_eq!(at(&lives, 99.0), 0.5, "it stands");
        assert_eq!(lives.tick(99.0), Ticked::default(), "and wants no frame");
        lives.does(&Effect::Flip("title".into()), 100.0);
        assert!(lives.tick(100.5).is_moving);
        let end = Ticked { heard: vec![(1, Value::Number(1.0))], ..Ticked::default() };
        assert_eq!(lives.tick(101.5), end);
        assert_eq!(lives.tick(102.0), Ticked::default());

        lives.follow(&[live("title", clock(true, true))], 200.0);
        assert_eq!(at(&lives, 203.0), 0.5, "it begins anew at its end");
        assert!(lives.tick(290.0).is_moving);
    }

    #[test]
    fn a_number_that_eases_runs_from_where_it_is_seen() {
        let mut lives = Lives::default();
        let said = |at| {
            let ease = Some(Ease::even(1000));
            [Live { ease, ..live("part", LiveValue::Number(at)) }]
        };
        lives.follow(&said(0.0), 0.0);
        lives.follow(&said(10.0), 0.0);
        assert_eq!(lives.number("part", 0.5), Some(5.0));
        lives.follow(&said(0.0), 0.5);
        assert_eq!(lives.number("part", 1.0), Some(2.5), "it turns around on its way");
        assert!(lives.tick(1.0).is_moving);
        assert!(!lives.tick(1.6).is_moving);
        lives.follow(&said(10.0), 2.0);
        lives.stands_still(true);
        assert_eq!(lives.number("part", 2.0), Some(10.0));
    }

    /// Regression: with less motion a clock was at its end at once and nobody heard of it.
    #[test]
    fn without_motion_a_clock_is_seen_at_its_end_and_says_so_when_its_time_is_over() {
        let mut lives = Lives::default();
        let half = LiveValue::Clock { ms: 2000, is_running: true, repeats: true, at: 0.5 };
        let all = [("title", clock(true, false)), ("turn", clock(true, true)), ("half", half)];
        lives.follow(&all.map(|(name, value)| live(name, value)), 10.0);
        lives.stands_still(true);
        let seen = |lives: &Lives| ["title", "turn", "half"].map(|own| lives.number(own, 10.5));
        assert_eq!(seen(&lives), [Some(1.0), Some(0.0), Some(0.5)], "what repeats where it begins");
        assert_eq!(lives.tick(10.5), Ticked { due: Some(1.5), ..Ticked::default() });
        let end = Ticked { heard: vec![(1, Value::Number(1.0))], ..Ticked::default() };
        assert_eq!((lives.tick(12.0), lives.tick(13.0)), (end, Ticked::default()));
    }

    #[test]
    fn a_pointer_lands_on_the_nearest_stop_and_the_arrows_walk_them() {
        let mut lives = Lives::default();
        let stops = vec![0.0, 0.25, 1.0];
        let over = LiveValue::Pointer { over: "chart".into(), stops };
        lives.follow(&[live("x", over)], 0.0);
        assert!(!lives.point("table", [0.9, 0.5]));
        assert!(lives.point("chart", [0.4, 0.5]));
        assert_eq!(lives.get("x", 0.0), Some([0.25, 0.5]));
        assert!(!lives.point("chart", [0.3, 0.5]), "the same stop");
        assert!(lives.step("chart", 1) && !lives.step("chart", 1), "the last one");
        assert_eq!(lives.get("x", 0.0), Some([1.0, 0.5]));
        assert!(lives.step("chart", -2));
        assert_eq!(lives.get("x", 0.0), Some([0.0, 0.5]));
    }

    #[test]
    fn one_player_plays_and_a_hand_brings_its_time() {
        let mut lives = Lives::default();
        let player = |clip| {
            let (clip, length) = (ClipId(clip), Span(20_000));
            LiveValue::Player(Box::new(Played { clip, length, ..Played::default() }))
        };
        lives.follow(&[live("left", player(1)), live("right", player(2))], 0.0);
        let seen = |lives: &Lives, now| ["left", "right"].map(|key| lives.get(key, now).unwrap());
        lives.does(&Effect::Flip("left".into()), 0.0);
        assert_eq!(seen(&lives, 2.0), [[2.0, 1.0], [0.0, 0.0]]);
        assert!(lives.tick(2.0).is_moving);
        lives.does(&Effect::Play("right".into(), true), 2.0);
        assert_eq!(seen(&lives, 3.0), [[2.0, 0.0], [1.0, 1.0]], "the other one stands");
        let both = [Effect::Set("right".into(), 9.0), Effect::Says("right".into())];
        assert_eq!(lives.says(&both, 3.0), Some(Value::Number(1.0)), "as the user saw it");
        assert_eq!(lives.says(&both[..1], 3.0), None);
        // Another clip under the name is another player.
        lives.follow(&[live("right", player(3))], 4.0);
        assert_eq!(lives.get("right", 5.0), Some([0.0, 0.0]));
        assert_eq!(lives.tick(5.0), Ticked::default());
    }

    fn player(key: &str, clip: u128) -> Live {
        let own = Played { clip: ClipId(clip), length: Span(20_000), ..Played::default() };
        live(key, LiveValue::Player(Box::new(own)))
    }

    /// Regression: a clip began to play under a pointer that rested where an answer put a new part.
    #[test]
    fn a_pointer_in_passing_stops_a_player_and_starts_none() {
        let mut lives = Lives::default();
        lives.follow(&[player("left", 1), live("open", LiveValue::Flag(false))], 0.0);
        let plays = |lives: &Lives| lives.get("left", 1.0).unwrap()[1] > 0.0;
        let [play, flip] = [Effect::Play("left".into(), true), Effect::Flip("left".into())];
        for own in [&play, &flip] {
            lives.does_in_passing(own, 1.0);
            assert!(!plays(&lives), "{own:?}");
        }
        lives.does(&play, 1.0);
        assert!(plays(&lives), "a click does");
        lives.does_in_passing(&flip, 1.0);
        assert!(!plays(&lives));
        let told = lives.does_in_passing(&Effect::Flip("open".into()), 1.0);
        assert_eq!(told, Some((1, Value::Bool(true))), "what plays nothing goes on as before");
    }

    /// Regression: a time under a pointer that rested opened a clip and took the player from another one.
    #[test]
    fn a_pointer_in_passing_takes_a_player_to_a_time_only_in_passing() {
        let mut lives = Lives::default();
        lives.follow(&[player("left", 1)], 0.0);
        lives.stands("left", PlayerNow::default());
        lives.does_in_passing(&Effect::Set("left".into(), 4.0), 1.0);
        lives.does_in_passing(&Effect::Step("left".into(), 1), 1.0);
        assert_eq!(lives.orders(), [("left".to_owned(), Steer::Pass(4.0))]);
    }

    /// Regression: of two players a click began, the one the view named last played, whichever the click
    /// named last.
    #[test]
    fn real_players_hear_what_a_hand_did_in_its_order() {
        let mut lives = Lives::default();
        lives.follow(&[player("left", 1), player("right", 2)], 0.0);
        for key in ["left", "right"] {
            lives.stands(key, PlayerNow::default());
        }
        let [left, right] = ["left", "right"].map(|key| Effect::Play(key.into(), true));
        for effect in [&right, &left, &Effect::Play("left".into(), false)] {
            lives.does(effect, 1.0);
        }
        let [left, right] = ["left", "right"].map(str::to_owned);
        let play = |is_on| Steer::Play(is_on);
        let all = [(right, play(true)), (left.clone(), play(true)), (left, play(false))];
        assert_eq!(lives.orders(), all);
        assert_eq!(lives.orders(), []);
    }

    #[test]
    fn a_clock_that_is_wound_goes_on_from_there() {
        let mut lives = Lives::default();
        lives.follow(&[live("time", clock(true, false)), live("stands", clock(false, false))], 0.0);
        let at = |lives: &Lives, key: &str, now| lives.number(key, now);
        assert_eq!(at(&lives, "time", 1.0), Some(0.5));
        assert_eq!(lives.turned("time", [0.25, 0.0], 1.0), None, "it is not at its end");
        assert_eq!(at(&lives, "time", 1.5), Some(0.5));
        assert_eq!(lives.turned("stands", [0.75, 0.0], 1.0), None);
        assert_eq!(at(&lives, "stands", 9.0), Some(0.75));
    }
}

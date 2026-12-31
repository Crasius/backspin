//! The clip trigger policy (DT-02): turns the events of every source into clip requests. Pure and
//! synchronous: the caller passes the events, the rounds and the time, so tests drive it without
//! a clock or a thread (RS-AGENT-07). The engine's runs decide their auto clips by it, the match
//! report's replay its clips (`bsp_events::report`), and [`split`] a long recording's clips.
//!
//! An auto clip holds a fight or a round, not a single kill: the
//! triggering events of one fight form a *group*, and a group becomes one clip with all of them as
//! markers. The rules, in the order they apply:
//! - No current game, or the game in `disabled_games`: the event is ignored. The per-game
//!   switch is the only one; there is none for every game.
//! - **The game's rule table.** Every rule below reads the current game's rule table
//!   (`AutoClipSettings::rules_for`): one target per kind the game declares, each with its
//!   switch and its seconds, the kinds a kind counts as, a streak's condition, and the game's
//!   fight span, watch and pause between clips. The policy resolves it once,
//!   when the caller names the game ([`TriggerPolicy::set_game`]; new settings are a new
//!   policy), never per event. A group keeps the table it opened with to its end, also when
//!   the game changes meanwhile. No rule names a kind: the rules are in the module
//!   `rules` and read the table and, of an event, its kind's id and its lead, both of which
//!   the event carries itself.
//! - **Counts as.** A kind may count as another (a headshot as a kill, a one-tap as a headshot
//!   and so as a kill); the table holds each kind's whole chain. Such an event stays one event
//!   and one marker; the chain only says which targets it satisfies.
//! - **A streak is counted, never sent.** A streak target (a multi-kill) is met by what the
//!   policy counts itself: the moments of a group that are or count as the streak's kind. One
//!   game moment is one event, so no count rides on an event beside the kills it counted:
//!   no source sends an event of a streak's kind.
//! - **Who takes part.** A moment takes part in a group when its own target is on, a target it
//!   counts as is on, or a streak target is on that counts a kind it is or counts as (a fight's
//!   kills make its multi-kill). Every other event, an event of a kind the game does not
//!   declare among them, is a marker only and lands in the markers of an auto clip whose
//!   window contains it. The user's bookmark never reaches the policy.
//! - **Fight span and watch** (a game that reports no rounds): a triggering event joins the open
//!   group when it comes at most `fight_span` after the group's first triggering event, at most
//!   `watch` after its last one, or inside the group's window (before its last post-roll ends,
//!   so two clips never show the same moment). Kills up to 1:30 apart become one clip, and the
//!   group then watches 30 s for more. Otherwise the open group is final and the event opens a
//!   new group, unless it falls within `cooldown` after the end of the last clip; then it is a
//!   marker only.
//! - **Rounds** (a source that reports them through [`TriggerPolicy::on_round`]: CS2): the group
//!   is the round. Every triggering event joins whatever the gaps while the round is played and
//!   while it is decided (a kill after the round's end, the round win), and the group is final
//!   when the next round starts, or `watch` after the round was decided when none starts (the
//!   match ended). An event of the next round never joins it. The first round state a game
//!   reports switches the policy to rounds until the game changes; until then the fight span and
//!   the watch apply.
//! - **A decided round** without round states ([`TriggerPolicy::on_round_decided`]: the split of
//!   a CS2 recording that kept none, told by its round wins): the open group that
//!   opened before the round was decided joins events `watch` after it at the latest (a kill
//!   after the round's end), as a decided round's group does; an event of the next round never
//!   joins it. The fight span and the watch still decide the groups, and a streak still needs
//!   the least count: a lost round tells nothing.
//! - **A run is its own clip** (an event with a lead, the time its moment ran before it, in a
//!   game without rounds: a KovaaK's highscore). It never joins the open group and nothing joins
//!   it: it is final
//!   once its post-roll has passed, whatever the fight span, the watch or the rounds. Each
//!   highscore is one clip with its own name, also when the next run's countdown starts inside
//!   the results the clip before holds; the two clips then share those seconds.
//! - **A run's clip holds its start**. A run whose window the ring rule below would cut
//!   after the run's start (a run longer than the replay buffer) makes no clip and stays a marker
//!   ([`PolicyStats::too_long`]); every other run's request names its start
//!   ([`ClipRequest::holds`]), and the recorder saves it only while the ring still holds that.
//! - **A moment with a lead in a round** (CS2's clutch, whose lead is the time since the player
//!   was the last one alive) is a moment of that round like any other: it joins the round's
//!   group, so its kills and it are one clip, which reaches back over its lead. It always ends
//!   the round it stands in, so where its window would not fit the ring rule below the clip's
//!   start is cut rather than a second clip of the round made. A lead longer than the buffer
//!   holds is cut, too: its end is what decides it, and the buffer still has that.
//! - **A target makes the clip**, in two ways only. A final group becomes a clip when it holds
//!   a moment whose own target, or a target it counts as, is on (a kill while Kill is on, a
//!   headshot while Headshot or Kill is on, a death, a round or a match won). Or a
//!   streak target is on and the group's count meets its condition (`Streak::is_met`).
//!   The count is the number of the group's moments that are or count as the streak's kind. In
//!   a fight under the fight span it has to reach the streak's least count: one kill fewer
//!   makes no clip, and every kill beyond joins the same clip. In a round, a group that opened
//!   while its game reported rounds, of a game whose streak declares tiers, the count is a
//!   chosen tier, everything from the last tier up counting as it. One fight or round is one
//!   clip whatever it crossed. A group without such a target saves nothing; its events stay
//!   markers, as every event stays one of manual clips and recordings.
//! - **The replay buffer serves the clip.** A group's window never spans more than `max_span`
//!   (the replay buffer's length) less [`RING_MARGIN`], and the group is final at the latest that
//!   long after its window's start, so the ring still holds the start when the clip is cut. An
//!   event that would stretch the window further opens a new group.
//! - A group's window is `[min(time - lead - pre_roll), max(time + post_roll)]` over its events,
//!   each with the rolls of its own target while that is on, else of the nearest target it
//!   counts as that is on, else of the first streak target that is on and counts it (a kill
//!   that only feeds a multi-kill brings the Multi-kill row's seconds; with Kill on it brings
//!   the Kill row's): `[first.time - pre_roll(first), last.time + post_roll(last)]` when the
//!   rolls are equal, and a later event with a longer pre-roll (a round won) reaches back
//!   further. So a streak's seconds reach its clip through the moments it counts, in every
//!   game alike. The lead is zero but for a run and a moment like it, whose event comes at its
//!   end: its pre-roll counts from its start. Times are the events' own, never the time of the poll or the
//!   save (regression `clip_window_uses_event_time_not_save_time`).
//! - **Two clips that share seconds share the moments in them.** A fight that is longer than a clip may
//!   be goes on in the next one, whose pre-roll reaches back into the clip before. The next one has
//!   every moment its window shows as a marker, also those of the clip before: who watches it sees the
//!   kill. Whether a group makes a clip and how many kills its streak has go by its own moments.
//! - [`TriggerPolicy::poll`] emits a final group once its last post-roll has passed, so the clip
//!   holds the moment after the event, and finishes the open group once it is final. The ring
//!   keeps minutes, and the ring rule above keeps the wait inside it. It emits the waiting final
//!   groups that are due first and finishes the open group only then, so the open group never
//!   pushes a due group out of the full queue: a round of polls at a time past every pending
//!   group (the recorder's cut of every pending auto clip) returns all of them, at most
//!   [`MAX_GROUPS`] (regression
//!   `a_poll_round_returns_four_due_final_groups_and_the_final_open_one_without_a_drop`).
//! - Auto clips per day are not decided here: the limit counts what the library holds, which
//!   only the recorder can read, so it decides each request the policy emits (its
//!   `clips::budget`).
//!
//! Bounded (RS-ENG-03): one open group; at most 4 final groups waiting for a poll; the last 64
//! events that are in none of them. Overflow drops the oldest; every drop and skip is in [`PolicyStats`]. A
//! poll drops only a waiting group that is not due yet; an event or a round start that ends the
//! open group drops the oldest whatever its end, since only a poll tells the policy the time.
//! Events should arrive in time order, as sources stamp them on arrival or at the frame they
//! saw; a late event joins the open group while its window fits the ring rule.

mod rules;
pub mod split;

use std::collections::VecDeque;
use std::sync::Arc;

use bsp_model::event::{Event, EventDef, RoundState};
use bsp_model::game::GameId;
use bsp_model::settings::{AutoClipSettings, RuleTable};
use bsp_model::time::{TimeSpan, Timestamp};

const READY_CAPACITY: usize = 4;
/// The most groups the policy holds at once: the final groups waiting for a poll and the open
/// one. No round of [`TriggerPolicy::poll`] calls returns more requests, also not one that cuts
/// every pending group at once, so a caller that queues each request (the recorder's disk
/// thread) sizes its queue by this.
pub const MAX_GROUPS: usize = READY_CAPACITY + 1;
const MARKER_CAPACITY: usize = 64;
/// How much shorter than the replay buffer a group's window stays, and how much earlier than its
/// start leaving the buffer a group is final (our own margin): the control thread's poll (4 Hz),
/// a control thread busy with a save, and the GOP a clip starts at fit inside it.
pub const RING_MARGIN: TimeSpan = TimeSpan::from_secs(5);

/// A clip the recorder should save from the replay ring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipRequest {
    pub start: Timestamp,
    pub end: Timestamp,
    /// Every event inside the window, in time order: the group's, the marker-only ones and those of the
    /// clip before (module doc, Two clips that share seconds).
    pub markers: Vec<Event>,
    pub game: GameId,
    /// What the clip must hold to be saved: a run's start (module doc, A run's clip holds its
    /// start); `None` for every other group.
    pub holds: Option<Timestamp>,
}

/// Counters since the policy was created. They only grow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PolicyStats {
    pub requests: u64,
    /// Events that joined an open group.
    pub merged: u64,
    /// Events kept as markers only: kinds that take no part, events in the cooldown, the events
    /// of groups that hit no target.
    pub markers: u64,
    pub cooldown_skipped: u64,
    /// Final groups that hit no target (module doc, A target makes the clip): no clip.
    pub no_target: u64,
    /// Rounds that started after one was decided: each ends the open group.
    pub round_ends: u64,
    /// Events ignored: auto clips off for the current game, or no game.
    pub game_skipped: u64,
    /// Final groups dropped because more than 4 waited for a poll.
    pub groups_dropped: u64,
    /// Runs longer than the replay buffer holds: no clip (module doc, A run's clip holds its
    /// start).
    pub too_long: u64,
    pub markers_dropped: u64,
}

/// Turns events into clip requests; see the module doc for the rules.
pub struct TriggerPolicy {
    settings: AutoClipSettings,
    /// The longest window: the replay buffer less [`RING_MARGIN`].
    limit: TimeSpan,
    /// The game that runs now with its rule table (module doc, The game's rule table).
    game: Option<(GameId, Arc<RuleTable>)>,
    rounds: Rounds,
    /// The last time a round was decided while the game reports no round states
    /// ([`TriggerPolicy::on_round_decided`]).
    decided: Option<Timestamp>,
    open: Option<Group>,
    ready: VecDeque<Group>,
    /// Events in no group, the last ones in time order: the marker-only ones and those whose clip is
    /// made.
    markers: VecDeque<Event>,
    /// The end of the last clip; the cooldown runs from here.
    last_end: Option<Timestamp>,
    stats: PolicyStats,
}

/// What the policy knows of the current game's rounds (module doc, Rounds).
#[derive(Clone, Copy, Debug)]
enum Rounds {
    /// The game reported no round state: the fight span and the watch end a group.
    Unreported,
    Playing,
    /// Decided at `since`.
    Over {
        since: Timestamp,
    },
}

/// Events that become one clip.
struct Group {
    game: GameId,
    /// Its game's rule table when it opened, which decides it to its end (module doc, The
    /// game's rule table).
    table: Arc<RuleTable>,
    events: Vec<Event>,
    start: Timestamp,
    end: Timestamp,
    first: Timestamp,
    last: Timestamp,
    /// A run's group, which nothing joins (module doc, A run is its own clip).
    run: bool,
    /// The group is a round: it opened while its game reported rounds (module doc, A target
    /// makes the clip).
    round: bool,
    /// The run's start, which its clip must hold (module doc, A run's clip holds its start).
    holds: Option<Timestamp>,
}

impl Group {
    /// A group of `event` in `game` with its rule table, a round or a fight, with the clip
    /// window `(start, end)`, cut to `limit` from its end; `run` for a run's.
    fn new(
        (game, table, round): (GameId, Arc<RuleTable>, bool),
        (event, run): (Event, bool),
        (start, end): (Timestamp, Timestamp),
        limit: TimeSpan,
    ) -> Self {
        let start = start.max(end - limit);
        let (first, last) = (event.time, event.time);
        let holds = run.then(|| event.time - event.lead);
        Self { game, table, events: vec![event], start, end, first, last, run, round, holds }
    }

    /// Whether the window was cut after the run's start it must hold.
    fn misses_its_start(&self) -> bool {
        self.holds.is_some_and(|start| self.start > start)
    }

    /// Whether the window would still span at most `limit` with `(start, end)` in it.
    fn fits(&self, (start, end): (Timestamp, Timestamp), limit: TimeSpan) -> bool {
        self.end.max(end).since(self.start.min(start)) <= limit
    }

    fn add(&mut self, event: Event, (start, end): (Timestamp, Timestamp)) {
        self.start = self.start.min(start);
        self.end = self.end.max(end);
        self.first = self.first.min(event.time);
        self.last = self.last.max(event.time);
        self.events.push(event);
    }

    /// Cuts the window to `limit` from its end; the events before it, which are the group's no
    /// more.
    fn cut(&mut self, limit: TimeSpan) -> Vec<Event> {
        self.start = self.start.max(self.end - limit);
        let start = self.start;
        self.events.extract_if(.., |event| event.time < start).collect()
    }
}

impl TriggerPolicy {
    /// `max_span` is the replay buffer's length: no clip is longer.
    pub fn new(settings: &AutoClipSettings, max_span: TimeSpan) -> Self {
        Self {
            settings: settings.clone(),
            limit: (max_span - RING_MARGIN).max(TimeSpan::ZERO),
            game: None,
            rounds: Rounds::Unreported,
            decided: None,
            open: None,
            ready: VecDeque::with_capacity(READY_CAPACITY),
            markers: VecDeque::with_capacity(MARKER_CAPACITY + 1),
            last_end: None,
            stats: PolicyStats::default(),
        }
    }

    /// The game that runs now with the kinds it declares; `None` when none does. The policy
    /// resolves the game's rule table here (module doc, The game's rule table). A group keeps
    /// the game and the table it started with; what the policy knew of the rounds goes with
    /// the game.
    pub fn set_game(&mut self, game: Option<(GameId, &[&'static EventDef])>) {
        let named = game.as_ref().map(|(id, _)| id);
        if self.game.as_ref().map(|(id, _)| id) != named {
            self.rounds = Rounds::Unreported;
            self.decided = None;
        }
        self.game = game.map(|(id, events)| {
            let table = Arc::new(self.settings.rules_for(&id, events));
            (id, table)
        });
    }

    /// The state of the current game's round, as its source reported it at `at` (module doc,
    /// Rounds). A round that starts after one was decided makes the open group final, so call
    /// this before the events of the same report.
    pub fn on_round(&mut self, round: RoundState, at: Timestamp) {
        self.rounds = match (self.rounds, round) {
            (Rounds::Over { .. }, RoundState::Playing) => {
                self.stats.round_ends += 1;
                self.finish_open();
                Rounds::Playing
            }
            (Rounds::Over { since }, RoundState::Over) => Rounds::Over { since },
            (Rounds::Unreported | Rounds::Playing, RoundState::Over) => Rounds::Over { since: at },
            (Rounds::Unreported | Rounds::Playing, RoundState::Playing) => Rounds::Playing,
        };
    }

    /// A round of the current game was decided at `at`, as an event that ends a round tells
    /// while the game reports no round states (module doc, A decided round). Once it reports
    /// them, [`TriggerPolicy::on_round`] decides and this is ignored.
    pub fn on_round_decided(&mut self, at: Timestamp) {
        if matches!(self.rounds, Rounds::Unreported) {
            self.decided = Some(at);
        }
    }

    /// An event of a source (module doc): it joins or opens a group, or stays a marker.
    pub fn on_event(&mut self, event: &Event) {
        let event = *event;
        let Some((game, table)) = self.clipping_game() else {
            self.stats.game_skipped += 1;
            return;
        };
        if !rules::takes_part(&table, &event) {
            self.keep_marker(event);
            return;
        }
        let window = rules::window(&table, &event);
        // Module doc: a run in a game without rounds, else a moment that ends its round.
        let has_lead = event.lead > TimeSpan::ZERO;
        let in_round = !matches!(self.rounds, Rounds::Unreported) || self.decided.is_some();
        let is_run = has_lead && !in_round;
        let joins = !is_run
            && self.open.as_ref().is_some_and(|open| {
                !open.run
                    && open.game == game
                    && self.reach(open).is_none_or(|reach| event.time <= reach)
                    && (has_lead || open.fits(window, self.limit))
            });
        if let Some(open) = self.open.as_mut().filter(|_| joins) {
            open.add(event, window);
            let before = open.cut(self.limit);
            self.stats.merged += 1;
            for event in before {
                self.keep_marker(event);
            }
            return;
        }
        self.finish_open();
        let cooling = self.last_end.is_some_and(|end| event.time < end + table.cooldown);
        if cooling {
            self.stats.cooldown_skipped += 1;
            self.keep_marker(event);
            return;
        }
        let round = !matches!(self.rounds, Rounds::Unreported);
        let group = Group::new((game, table, round), (event, is_run), window, self.limit);
        if group.misses_its_start() {
            self.stats.too_long += 1;
            self.keep_marker(event);
            return;
        }
        self.open = Some(group);
    }

    /// The next clip request that is due at `now`. Call it until it returns `None`. The final
    /// groups that are due go first; only then is the open group finished, so it never pushes a
    /// due group out of the full queue (module doc).
    pub fn poll(&mut self, now: Timestamp) -> Option<ClipRequest> {
        self.poll_heard(now, now)
    }

    /// [`Self::poll`] at `now` while the events are known only up to `heard`, since some are still
    /// on their way: what a later one could change waits for it, but never past the time the
    /// replay buffer would lose the clip's start.
    pub fn poll_heard(&mut self, heard: Timestamp, now: Timestamp) -> Option<ClipRequest> {
        if let Some(request) = self.next_due(heard, now) {
            return Some(request);
        }
        let is_final = |open: &Group| heard >= self.final_at(open) || self.leaves(open, now);
        if self.open.as_ref().is_some_and(is_final) {
            self.finish_open();
        }
        self.next_due(heard, now)
    }

    /// Whether the replay buffer is about to lose the start of `group` at `now`.
    fn leaves(&self, group: &Group, now: Timestamp) -> bool {
        now >= group.start + self.limit
    }

    /// The next waiting final group that is due at `now`, as a request.
    fn next_due(&mut self, heard: Timestamp, now: Timestamp) -> Option<ClipRequest> {
        let is_due =
            |group: &Group| heard >= group.end || (now >= group.end && self.leaves(group, now));
        if !self.ready.front().is_some_and(is_due) {
            return None;
        }
        let group = self.ready.pop_front()?;
        self.stats.requests += 1;
        let request = self.request(&group);
        for event in group.events {
            self.remember(event);
        }
        Some(request)
    }

    pub fn stats(&self) -> PolicyStats {
        self.stats
    }

    /// The current game and its rule table while it makes auto clips.
    fn clipping_game(&self) -> Option<(GameId, Arc<RuleTable>)> {
        let (game, table) = self.game.as_ref()?;
        let off = self.settings.disabled_games.contains(game);
        (!off).then(|| (game.clone(), Arc::clone(table)))
    }

    /// The latest time an event can join `group` by the gaps or the round; `None` while its round
    /// is played (module doc).
    fn reach(&self, group: &Group) -> Option<Timestamp> {
        if group.run {
            return Some(group.end);
        }
        let watch = group.table.watch;
        match self.rounds {
            Rounds::Unreported => {
                let span = group.first + group.table.fight_span;
                let reach = group.end.max(span).max(group.last + watch);
                let decided = self.decided.filter(|at| *at >= group.first);
                Some(decided.map_or(reach, |at| reach.min(group.end.max(at + watch))))
            }
            Rounds::Playing => None,
            Rounds::Over { since } => Some(group.end.max(since + watch)),
        }
    }

    /// When `group` is final: once its reach has passed, and at the latest once waiting longer
    /// would let its window's start leave the replay buffer.
    fn final_at(&self, group: &Group) -> Timestamp {
        let ring = group.start + self.limit;
        self.reach(group).map_or(ring, |reach| reach.min(ring))
    }

    fn finish_open(&mut self) {
        let Some(group) = self.open.take() else { return };
        if !rules::makes_a_clip(&group.table, &group.events, group.round) {
            self.stats.no_target += 1;
            for event in group.events {
                self.keep_marker(event);
            }
            return;
        }
        self.last_end = Some(self.last_end.map_or(group.end, |end| end.max(group.end)));
        if self.ready.len() >= READY_CAPACITY {
            self.ready.pop_front();
            self.stats.groups_dropped += 1;
        }
        self.ready.push_back(group);
    }

    fn keep_marker(&mut self, event: Event) {
        self.stats.markers += 1;
        self.remember(event);
    }

    /// Keeps `event` for the clips whose window holds it.
    fn remember(&mut self, event: Event) {
        let at = self.markers.partition_point(|own| own.time <= event.time);
        self.markers.insert(at, event);
        if self.markers.len() > MARKER_CAPACITY {
            self.markers.pop_front();
            self.stats.markers_dropped += 1;
        }
    }

    fn request(&self, group: &Group) -> ClipRequest {
        let Group { start, end, holds, .. } = *group;
        let inside = self.markers.iter().filter(|m| m.time >= start && m.time <= end);
        let mut markers: Vec<Event> = group.events.iter().chain(inside).copied().collect();
        markers.sort_by_key(|event| event.time);
        ClipRequest { start, end, markers, game: group.game.clone(), holds }
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

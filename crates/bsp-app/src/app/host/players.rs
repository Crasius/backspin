//! The clips that play in views of add-ons ([`ui_view::Players`]).
//!
//! - **One plays.** All of them share one player, which is empty until the user has one of them do something:
//!   then it opens that one's clip. What a view says opens nothing, and neither does a pointer in passing
//!   ([`Steer::Pass`]). The one before it stays at its time, as a still. The clip viewer has a player of its
//!   own, and the two have one decoder by turns ([`ui_player::OneDecoder`]): the one the user began last goes
//!   on, the other stands at its last picture.
//! - **What is still to come** of what the user began, a play or steps in a clip that opens, is for the
//!   [`Turn`](ui_player::Turn) it was asked in, and ends with that.
//! - **What the view says** of the open one holds while it plays: the part that repeats, what is heard.
//! - **Its file** is looked up after the frame ([`end`]): while a page is drawn, the library is the page's. A
//!   file that changes, moves or goes is let go in the same frame.
//! - **A clip that is only in a storage** plays from its copy as in the clip viewer: through the same opener,
//!   with the same waits and the same words ([`Remote`]). Nothing goes to the storage before the user has it
//!   play, and its stream ends with it. The user asked for it, so it may come while a game runs.
//! - **It ends** with the first frame that does not draw it, with its clip, and with the run of its add-on,
//!   also while nobody sees the window ([`ClipPlayers::end_runs`]). A stage of an add-on, the clip viewer and
//!   a window nobody sees pause it, and it does not go on by itself.
//! - **When the page is drawn** for it: where what the views show of its time changes
//!   ([`Players::watches`]). The picture and the playhead go on without the page.
//! - **How loud** is the user's own level in the clip viewer, which changes with this one.
//!
//! **Bound:** one decoder with the clip viewer, one stream, a time for each player on the page, and the rows
//! of pictures of the clips on it in [`ui_editor::strips::HOT_BUDGET`]. A page without players holds none of
//! it.

mod one;
mod rows;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::op::Track;
use backspin_contract::view::{Played, PlayerNow, Steer};
use bsp_model::clip::AudioTrackKind;
use bsp_model::ids;
use bsp_model::time::{Clock, TimeSpan};
use egui::{Context, CornerRadius, Id, Rect, Ui};
use ui_editor::strips::Stores;
use ui_editor::{Playback, Remote, Says};
use ui_library::Library;
use ui_player::{Env, Listening, Marks, OneDecoder, Place, Player, PlayerState, Sound, Speed};
use ui_view::{Film, Level, Places, Players, Playhead, Run, Strip, Whose};

use self::one::{File, Name, One, Open};
use self::rows::Rows;
use super::library_id;
use crate::app::App;
use crate::app::stage::Stage;

/// Longer than a clip: nothing on the page changes by itself.
const NEVER: TimeSpan = TimeSpan::from_secs(24 * 3600);

pub struct ClipPlayers {
    player: Player,
    all: HashMap<Name, One>,
    open: Option<Open>,
    /// The views that were drawn in this frame, and the players they named.
    drawn: HashSet<Id>,
    named: HashSet<Name>,
    /// When something they show of the open one's time changes, and how far its playhead goes until it is
    /// drawn elsewhere.
    changes: Vec<TimeSpan>,
    step: Option<TimeSpan>,
    /// Nobody sees the window.
    is_unseen: bool,
    rows: Rows,
    /// The level the user set in this frame.
    heard: Option<Listening>,
}

fn span(seconds: f64) -> TimeSpan {
    TimeSpan::from_secs_f64(seconds)
}

/// What add-ons call it.
fn track_of(kind: AudioTrackKind) -> Track {
    match kind {
        AudioTrackKind::Game => Track::Game,
        AudioTrackKind::System => Track::Others,
        AudioTrackKind::Microphone => Track::Microphone,
    }
}

impl ClipPlayers {
    /// Players with `sound` that have `decoder` by turns with the clip viewer, and read and keep their rows of
    /// pictures in `stores`.
    pub fn new(
        ctx: &Context,
        clock: Arc<dyn Clock>,
        (sound, decoder): (Sound, &OneDecoder),
        stores: Stores,
    ) -> Self {
        Self {
            player: Player::new(Env::new(ctx, clock, sound).sharing(decoder), Place::Within),
            all: HashMap::new(),
            open: None,
            drawn: HashSet::new(),
            named: HashSet::new(),
            changes: Vec::new(),
            step: None,
            is_unseen: false,
            rows: Rows::new(stores),
            heard: None,
        }
    }

    /// The one that plays stands still.
    pub fn pause(&mut self) {
        if let Some(open) = &mut self.open {
            (open.plays, open.goes_round) = (false, false);
        }
        if self.player.state() == PlayerState::Playing {
            self.player.pause();
        }
    }

    /// Lets go of the file of `clip`.
    pub fn let_go(&mut self, clip: ids::ClipId) {
        let open = self.open.as_ref().and_then(|open| self.all.get(&open.name));
        if open.is_some_and(|own| library_id(own.clip) == Some(clip)) {
            self.close();
        }
    }

    /// Lets go of the clip whose add-on does not run any more. To ask in every pass, drawn or not.
    pub fn end_runs(&mut self, places: &Places) {
        if self.open.as_ref().is_some_and(|open| !places.is_running(open.run)) {
            self.close();
        }
    }

    /// Whether anybody sees the window. While nobody does none of them plays, and none goes on afterwards.
    pub fn set_unseen(&mut self, is_unseen: bool) {
        self.is_unseen = is_unseen;
        if is_unseen {
            self.pause();
        }
        self.player.set_unseen(is_unseen);
    }

    /// Whether one of them has a clip.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Lets the pictures go; those that are drawn next are made anew.
    pub fn forget_pictures(&mut self) {
        self.player.forget_pictures();
        self.rows.clear();
    }

    /// The clip that is open.
    #[cfg(test)]
    pub fn clip(&self) -> Option<ids::ClipId> {
        library_id(self.all.get(&self.open.as_ref()?.name)?.clip)
    }

    #[cfg(test)]
    pub fn player(&self) -> &Player {
        &self.player
    }

    /// How many rows of pictures it holds.
    #[cfg(test)]
    pub fn held_rows(&self) -> usize {
        self.rows.held()
    }

    fn is_playing(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.plays)
            || self.player.state() == PlayerState::Playing
    }

    /// The name of `whose` player, which is on the page from now on: a new one when it stands there for the
    /// first time or has another clip now.
    fn known(&mut self, whose: Whose<'_>) -> Name {
        let name = (whose.view, whose.key.to_owned());
        if self.all.get(&name).is_some_and(|own| own.clip != whose.own.clip) {
            if self.has_open(&name) {
                self.close();
            }
            self.all.remove(&name);
        }
        self.all.entry(name.clone()).or_insert_with(|| One::new(whose.own));
        name
    }

    fn has_open(&self, name: &Name) -> bool {
        self.open.as_ref().is_some_and(|open| open.name == *name)
    }

    /// The player is this one's from now on, and has the decoder.
    fn takes(&mut self, name: &Name, run: Run) {
        if self.has_open(name) {
            let has_failed = matches!(self.says(), Some(Says::Fails(_)));
            if has_failed {
                self.keep_time();
            }
            let turn = self.player.take_over();
            if let Some(open) = &mut self.open {
                open.turn = turn;
                // The user tries again.
                open.is_new |= has_failed;
            }
            return;
        }
        self.close();
        let Some(one) = self.all.get(name) else { return };
        self.player.set_speed(one.speed);
        self.open = Some(Open {
            name: name.clone(),
            run,
            turn: self.player.take_over(),
            is_new: true,
            plays: false,
            goes_round: false,
            steps: Vec::new(),
            still: one.still(),
            file: None,
            copy: None,
        });
    }

    /// Drops what is still to come of what the user began before they turned to another player. Whether they
    /// did.
    fn drops_what_is_over(&mut self) -> bool {
        let Some(open) = &mut self.open else { return true };
        let is_over = !self.player.holds(open.turn);
        if is_over {
            (open.plays, open.goes_round) = (false, false);
            open.steps.clear();
        }
        is_over
    }

    fn close(&mut self) {
        self.keep_time();
        let Some(open) = self.open.take() else { return };
        self.player.close();
        // After the player, whose thread reads the stream until then.
        if let Some(copy) = open.copy {
            copy.close();
        }
    }

    /// The open one stands where the player has its clip.
    fn keep_time(&mut self) {
        if self.player.clip().is_some()
            && let Some(open) = &self.open
            && let Some(one) = self.all.get_mut(&open.name)
        {
            one.at = self.player.position();
        }
    }

    /// What the open one waits for, or why it does not play.
    fn says(&self) -> Option<Says> {
        match (&self.open.as_ref()?.copy, self.player.state()) {
            (Some(copy), state) => copy.says(state),
            (None, PlayerState::Failed(reason)) => Some(Says::Fails(reason.sentence().to_owned())),
            _ => None,
        }
    }

    /// The same for `whose` player, once its clip was looked up.
    fn says_of(&self, whose: Whose<'_>) -> Option<Says> {
        let open = self.open.as_ref().filter(|open| !open.is_new)?;
        let is_it = (open.name.0, open.name.1.as_str()) == (whose.view, whose.key);
        self.says().filter(|_| is_it)
    }

    /// Hands the player what came of the open one's copy.
    fn poll(&mut self) {
        let Some(open) = &mut self.open else { return };
        if let Some(copy) = &mut open.copy
            && copy.poll(&mut self.player)
            && let Some(one) = self.all.get(&open.name)
        {
            // Where the user took it meanwhile.
            self.player.bring(one.at);
        }
    }

    /// Looks the clip of the open one up and opens it, from its file or its copy.
    fn opens(&mut self, (library, stage): (&Library, &Stage), ctx: &Context) {
        let Some(open) = self.open.as_mut().filter(|open| open.is_new) else { return };
        let Some(one) = self.all.get(&open.name) else { return };
        open.is_new = false;
        open.file = File::of(library, one.clip);
        let entry = library_id(one.clip).and_then(|clip| library.entry(clip));
        if let Some(copy) = &mut open.copy {
            copy.try_again(&mut self.player);
            // It is the same wish, though the player had no clip for a moment.
            open.turn = self.player.take_over();
        } else if let Some(entry) = entry.filter(|entry| !library.is_here(entry.id)) {
            let ctx = ctx.clone();
            let wake = Arc::new(move || ctx.request_repaint());
            open.copy = Some(Remote::start(stage.copy_of(entry), wake));
        } else {
            // One that is gone fails with the player's own words for it.
            let video = open.file.as_ref().map(|file| file.path.clone()).unwrap_or_default();
            self.player.open(&video);
            self.player.seek(one.at);
        }
        ctx.request_repaint();
    }

    /// The open player goes by what the view says of it now.
    fn follow(&mut self, own: &Played) {
        let Some(open) = self.open.as_mut().filter(|open| !open.is_new) else { return };
        for pictures in std::mem::take(&mut open.steps) {
            self.player.step(pictures);
        }
        let part = own.part().map(|(from, to)| (span(from), span(to)));
        self.player.set_stop(part.map(|(_, to)| to));
        self.hears(own);
        let is_beyond = own.is_beyond(self.player.position_seen().as_secs_f64());
        let state = self.player.state();
        let Some(open) = &mut self.open else { return };
        let plays = std::mem::take(&mut open.plays);
        let went_round = std::mem::replace(&mut open.goes_round, false);
        match (state, part) {
            (PlayerState::Ready | PlayerState::Ended, _) if plays => {
                if let Some((from, _)) = part.filter(|_| is_beyond) {
                    self.player.seek(from);
                }
                self.player.play();
                open.goes_round = part.is_some();
            }
            // Around the end of the part. A clip that was over before the view said one stays so.
            (PlayerState::Ended, Some((from, _))) if went_round => {
                self.player.seek(from);
                self.player.play();
                open.goes_round = true;
            }
            (PlayerState::Playing, Some((from, _))) => {
                open.goes_round = true;
                if is_beyond {
                    self.player.seek(from);
                    if let Some(one) = self.all.get_mut(&open.name) {
                        one.brought += 1;
                    }
                }
            }
            (PlayerState::Loading, _) => open.plays = plays,
            _ => {}
        }
    }

    /// Only the tracks the view names are heard.
    fn hears(&mut self, own: &Played) {
        let is_left_out =
            |kind| own.tracks.as_ref().is_some_and(|all| !all.contains(&track_of(kind)));
        let tracks = self.player.tracks().iter().enumerate();
        let changed: Vec<_> = tracks
            .map(|(index, track)| (index, track.muted, is_left_out(track.info.kind)))
            .filter(|(_, is_muted, is_left_out)| is_muted != is_left_out)
            .collect();
        for (index, _, is_left_out) in changed {
            self.player.set_muted(index, is_left_out);
        }
    }

    /// A place in the clip nearest to `seconds`.
    fn within(&self, own: &Played, seconds: f64) -> TimeSpan {
        let end = self.player.clip().map_or_else(|| span(own.length.secs()), |clip| clip.duration);
        span(seconds).min(end).max(TimeSpan::ZERO)
    }

    /// What only the user does.
    fn by_hand(&mut self, (name, run): (&Name, Run), own: &Played, to: Steer) {
        if self.is_unseen {
            return;
        }
        self.takes(name, run);
        let (plays, runs) = (self.is_playing(), self.player.state() == PlayerState::Playing);
        let Some(open) = &mut self.open else { return };
        match to {
            Steer::Play(true) => open.plays = !runs,
            Steer::PlayOrPause if !plays => open.plays = true,
            Steer::GoTo(at) if !own.is_beyond(at) => {}
            _ => self.pause(),
        }
        if let Some(at) = self.moves(name, own, to)
            && let Some(one) = self.all.get_mut(name)
        {
            one.at = at;
            one.jumps += 1;
        }
        if self.player.clip().is_some() {
            self.follow(own);
        }
    }

    /// Where the user takes the open player, when `to` is such a way.
    fn moves(&mut self, name: &Name, own: &Played, to: Steer) -> Option<TimeSpan> {
        let is_there = self.player.clip().is_some();
        let open = self.open.as_mut()?;
        let at = match to {
            Steer::Step(pictures) if is_there && !open.is_new => {
                self.player.step(pictures);
                return Some(self.player.position_seen());
            }
            // Where its pictures lie is known once it is there.
            Steer::Step(pictures) => {
                match open.steps.last_mut() {
                    Some(last) if last.signum() == pictures.signum() => *last += pictures,
                    _ => open.steps.push(pictures),
                }
                return Some(self.all.get(name)?.at);
            }
            Steer::GoTo(at) | Steer::Drag(at) => {
                open.steps.clear();
                self.within(own, at)
            }
            _ => return None,
        };
        if is_there && matches!(to, Steer::Drag(_)) {
            self.player.scrub(at);
        } else {
            self.player.seek(at);
        }
        Some(at)
    }

    /// The page is drawn: when it is drawn next while the open one plays.
    fn marks(&mut self) {
        let mut at = std::mem::take(&mut self.changes);
        at.sort_unstable();
        at.dedup();
        let head = self.step.take();
        let is_far_away = self.open.as_ref().is_some_and(|open| open.copy.is_some());
        let every = if is_far_away { Remote::EVERY } else { NEVER };
        let marks = Marks { every, at, head, over: Vec::new(), turns: Vec::new() };
        self.player.watch(Some(marks));
    }
}

impl Players for ClipPlayers {
    fn now(&mut self, whose: Whose<'_>) -> Option<PlayerNow> {
        let name = self.known(whose);
        self.named.insert(name.clone());
        if whose.run.is_none() && self.has_open(&name) {
            self.close();
        }
        let is_open = self.has_open(&name);
        let is_there = is_open && self.player.clip().is_some();
        if is_there {
            self.follow(whose.own);
        }
        let still = self.all.get(&name).map(One::now).unwrap_or_default();
        if !is_open {
            return Some(still);
        }
        let at = if is_there { self.player.position_seen().as_secs_f64() } else { still.at };
        let is_playing = self.is_playing();
        let is_at_rest = !is_playing && self.player.is_at_rest();
        Some(PlayerNow { at, is_playing, is_at_rest, ..still })
    }

    fn watches(&mut self, whose: Whose<'_>, at: Vec<f64>) {
        if self.has_open(&(whose.view, whose.key.to_owned())) {
            self.changes.extend(at.into_iter().map(span));
        }
    }

    fn steer(&mut self, whose: Whose<'_>, order: Steer) {
        let Some(run) = whose.run else { return };
        let name = self.known(whose);
        let is_open = self.has_open(&name);
        match order {
            Steer::Play(false) => {
                if is_open {
                    self.pause();
                }
            }
            // None of these opens a clip or takes the decoder.
            Steer::Speed(speed) => {
                let speed = Speed::of(speed);
                if let Some(one) = self.all.get_mut(&name) {
                    one.speed = speed;
                }
                if is_open {
                    self.player.set_speed(speed);
                }
            }
            Steer::Bring(to) | Steer::Pass(to) => {
                let is_the_users = matches!(order, Steer::Pass(_));
                let at = if is_open { self.within(whose.own, to) } else { span(to) };
                if let Some(one) = self.all.get_mut(&name) {
                    one.at = at;
                    let count = if is_the_users { &mut one.jumps } else { &mut one.brought };
                    *count += 1;
                }
                if !is_open {
                    return;
                }
                if is_the_users && whose.own.is_beyond(to) {
                    self.pause();
                }
                self.player.bring(at);
            }
            _ => self.by_hand((&name, run), whose.own, order),
        }
    }

    fn film(&mut self, ui: &mut Ui, whose: Whose<'_>, rect: Rect, corners: CornerRadius) -> Film {
        let name = self.known(whose);
        let Some(open) = self.open.as_ref().filter(|open| open.name == name) else {
            return Film::Still(self.all.get(&name).and_then(One::still));
        };
        let still = open.still;
        if let Some(why) = self.fault(whose) {
            return Film::Fails(why);
        }
        self.player.show(ui, rect, corners);
        if self.player.shown().is_some() { Film::Shown } else { Film::Still(still) }
    }

    fn waits(&self, whose: Whose<'_>) -> Option<String> {
        match self.says_of(whose)? {
            Says::Waits(words) => Some(words),
            Says::Fails(_) => None,
        }
    }

    fn fault(&self, whose: Whose<'_>) -> Option<String> {
        match self.says_of(whose)? {
            Says::Fails(why) => Some(why),
            Says::Waits(_) => None,
        }
    }

    fn strip(&mut self, clip: ClipId) -> Strip {
        self.rows.of(clip)
    }

    fn playhead(&mut self, whose: Whose<'_>, pixels: f32) -> Option<Playhead> {
        let name = (whose.view, whose.key.to_owned());
        if !self.has_open(&name) || self.player.clip().is_none() {
            return None;
        }
        let length = whose.own.length.secs();
        let step = span(length / f64::from(pixels.max(1.0)));
        self.step = Some(self.step.map_or(step, |own| own.min(step)));
        let head = self.player.head();
        Some(Box::new(move |painter, rect, shapes| {
            head.paint(painter, rect, move |at| {
                let part = if length > 0.0 { at.as_secs_f64() / length } else { 0.0 };
                shapes(ui_theme::narrow(part))
            });
        }))
    }

    fn level(&self) -> Level {
        let Listening { volume, muted } = self.player.listening();
        Level { volume, is_muted: muted }
    }

    fn set_level(&mut self, level: Level) {
        let own = Listening { volume: level.volume, muted: level.is_muted };
        self.player.set_listening(own);
        self.heard = Some(own);
    }

    fn drawn(&mut self, view: Id) {
        self.drawn.insert(view);
    }
}

/// Before anything is drawn: the players as they are in this frame, one of all that plays.
pub fn begin(app: &mut App, ctx: &Context) {
    let own = &mut app.players;
    own.rows.begin(ctx);
    own.player.update();
    own.poll();
    own.drops_what_is_over();
    if matches!(own.says(), Some(Says::Fails(_))) {
        // The next click has it try again. A play whose copy is lost would wait for that one.
        own.pause();
    }
    let Playback { volume, muted, .. } = app.stage.editor().playback();
    let level = Listening { volume, muted };
    if own.player.listening() != level {
        own.player.set_listening(level);
    }
}

/// All is drawn: what nobody drew ends, and a clip the user began opens.
pub fn end(app: &mut App, ctx: &Context) {
    let own = &mut app.players;
    let (drawn, named) = (std::mem::take(&mut own.drawn), std::mem::take(&mut own.named));
    // One the user turned away from before it was opened stays shut.
    let is_early = own.open.as_ref().is_some_and(|open| open.is_new);
    let is_left = is_early && own.drops_what_is_over();
    let is_there = |name: &Name| drawn.contains(&name.0) && named.contains(name);
    let is_kept = |open: &Open| {
        let clip = own.all.get(&open.name).map(|one| one.clip);
        let file = clip.and_then(|clip| File::of(&app.library, clip));
        is_there(&open.name) && (open.is_new || open.file == file)
    };
    if is_left || own.open.as_ref().is_some_and(|open| !is_kept(open)) {
        own.close();
        ctx.request_repaint();
    }
    own.all.retain(|name, _| is_there(name));
    own.opens((&app.library, &app.stage), ctx);
    own.marks();
    if let Some(Listening { volume, muted }) = own.heard.take() {
        let playback = Playback { volume, muted, ..app.stage.editor().playback() };
        app.stage.set_playback(playback);
    }
    Rows::end(app, ctx);
}

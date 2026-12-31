//! The clips that play in views of add-ons ([`ui_view::Players`]).
//!
//! - **One plays.** All of them share one player, which is empty until the user has one of them do something:
//!   then it opens that one's clip. What a view says opens nothing, and neither does a pointer in passing
//!   ([`Steer::Pass`]). The one before it stays at its time, as a still. The clip viewer has a player of its
//!   own, and the two have one decoder by turns ([`ui_player::OneDecoder`]): the one the user began last goes
//!   on, the other stands at its last picture.
//! - **What is still to come** of what the user began, a play or steps in a clip that opens, is for the
//!   [`Turn`] it was asked in, and ends with that.
//! - **What the view says** of the open one holds while it plays: the part that repeats, what is heard.
//! - **Its file** is looked up after the frame ([`end`]): while a page is drawn, the library is the page's. A
//!   file that changes, moves or goes is let go in the same frame.
//! - **It ends** with the first frame that does not draw it, with its clip, and with the run of its add-on,
//!   also while nobody sees the window ([`ClipPlayers::end_runs`]). A stage of an add-on, the clip viewer and
//!   a window nobody sees pause it, and it does not go on by itself.
//! - **When the page is drawn** for it: where what the views show of its time changes
//!   ([`Players::watches`]). The picture and the playhead go on without the page.
//! - **How loud** is the user's own level in the clip viewer, which changes with this one.
//!
//! **Bound:** one decoder with the clip viewer, a time for each player on the page, and the rows of pictures
//! of the clips on it in [`ui_editor::strips::HOT_BUDGET`]. A page without players holds none of it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use backspin_contract::clip::{ClipId, Span, millis};
use backspin_contract::op::Track;
use backspin_contract::view::{Played, PlayerNow, Steer};
use bsp_model::clip::AudioTrackKind;
use bsp_model::ids;
use bsp_model::time::{Clock, TimeSpan, WallTime};
use bsp_model::units::ByteSize;
use bsp_store::library::ClipEntry;
use egui::{Context, CornerRadius, Id, Rect, Ui};
use ui_editor::Playback;
use ui_editor::strips::{self, Made, Stores, StripKey, Strips};
use ui_library::Library;
use ui_player::{
    Env, Listening, Marks, OneDecoder, Place, Player, PlayerState, Sound, Speed, Turn,
};
use ui_view::{Film, Level, Places, Players, Playhead, Run, Strip, Whose};

use super::library_id;
use crate::app::App;

/// What a view shows and about what, and what it calls its player.
type Name = (Id, String);

/// Longer than a clip: nothing on the page changes by itself.
const NEVER: TimeSpan = TimeSpan::from_secs(24 * 3600);

/// One of the players on the page.
struct One {
    clip: ClipId,
    /// Where it stands; the open one has a newer time once its clip is there.
    at: TimeSpan,
    speed: Speed,
    /// How often the user took it somewhere ([`PlayerNow::jumps`]).
    jumps: u32,
    /// The same for the view ([`PlayerNow::brought`]).
    brought: u32,
}

impl One {
    fn new(own: &Played) -> Self {
        let (at, speed) = (span(own.at.secs()), Speed::NORMAL);
        Self { clip: own.clip, at, speed, jumps: 0, brought: 0 }
    }

    /// The time of its still; at the start it is the clip's own picture.
    fn still(&self) -> Option<Span> {
        (self.at > TimeSpan::ZERO).then(|| millis(self.at.as_millis()))
    }

    fn now(&self) -> PlayerNow {
        let &Self { at, speed, jumps, brought, .. } = self;
        let (at, speed) = (at.as_secs_f64(), speed.times());
        PlayerNow { at, jumps, brought, speed, ..PlayerNow::default() }
    }
}

/// The one that has the player.
struct Open {
    name: Name,
    /// The run of the add-on that shows it.
    run: Run,
    /// The turn in which the user had it do something last. What is still to come is for that.
    turn: Turn,
    /// Its clip is still to be looked up.
    is_new: bool,
    /// It plays as soon as it can.
    plays: bool,
    /// It plays a part that repeats: then its end is not the end of the play.
    goes_round: bool,
    /// So many pictures the user went on, or back, before its clip was there to count them: one after the
    /// other, for the clip's ends hold them. One for each time they changed the direction.
    steps: Vec<i32>,
    /// Its still until the first picture is there.
    still: Option<Span>,
    /// What was opened; none for a clip that was gone.
    file: Option<File>,
}

/// The file of a clip as the library had it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct File {
    path: PathBuf,
    size: ByteSize,
    modified: WallTime,
    is_here: bool,
}

impl File {
    fn of(library: &Library, clip: ClipId) -> Option<Self> {
        let entry = library.entry(library_id(clip)?)?;
        let is_here = library.is_here(entry.id);
        Some(Self {
            path: entry.video_path.clone(),
            size: entry.size,
            modified: entry.modified,
            is_here,
        })
    }
}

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
        self.rows.strips.clear();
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
        self.rows.strips.held()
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
            let has_failed = matches!(self.player.state(), PlayerState::Failed(_));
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
        let Some(open) = self.open.take() else { return };
        if self.player.clip().is_some()
            && let Some(one) = self.all.get_mut(&open.name)
        {
            one.at = self.player.position();
        }
        self.player.close();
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
        let marks = Marks { every: NEVER, at, head, over: Vec::new(), turns: Vec::new() };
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

    fn fault(&self, whose: Whose<'_>) -> Option<String> {
        let open = self.open.as_ref()?;
        let is_it = !open.is_new && (open.name.0, open.name.1.as_str()) == (whose.view, whose.key);
        match self.player.state() {
            PlayerState::Failed(reason) if is_it => Some(reason.sentence().to_owned()),
            _ => None,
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

/// The rows of pictures on the page, made as those of the clip viewer are.
struct Rows {
    strips: Strips,
    stores: Stores,
    /// The clips of this frame, and what is made for each.
    asked: Vec<ClipId>,
    keys: HashMap<ClipId, StripKey>,
    tick: (u64, f64),
    send: Sender<Made>,
    came: Receiver<Made>,
}

impl Rows {
    fn new(stores: Stores) -> Self {
        let (send, came) = mpsc::channel();
        let (strips, asked, keys) = (Strips::default(), Vec::new(), HashMap::new());
        Self { strips, stores, asked, keys, tick: (0, 0.0), send, came }
    }

    fn of(&mut self, clip: ClipId) -> Strip {
        self.asked.push(clip);
        let own = self.keys.get(&clip).and_then(|key| self.strips.drawn(key, self.tick));
        own.map(|own| Strip { cells: own.cells.clone(), aspect: own.aspect }).unwrap_or_default()
    }

    fn begin(&mut self, ctx: &Context) {
        self.tick = (ctx.cumulative_pass_nr(), ctx.input(|input| input.time));
        while let Ok(made) = self.came.try_recv() {
            self.strips.arrived(ctx, made, self.tick);
        }
    }

    /// Has the rows of this frame's clips made, and lets the others go.
    fn end(app: &mut App, ctx: &Context) {
        let own = &mut app.players.rows;
        own.keys.clear();
        let entry = |clip| Some((clip, app.library.entry(library_id(clip)?)?));
        let mut asked: Vec<_> = own.asked.drain(..).filter_map(entry).collect();
        asked.sort_by_key(|(clip, _)| *clip);
        asked.dedup_by_key(|(clip, _)| *clip);
        let size = |(_, entry): &(ClipId, &ClipEntry)| {
            [entry.sidecar.video.width, entry.sidecar.video.height]
        };
        let sizes: Vec<_> = asked.iter().map(size).collect();
        let height = strips::height_of_all(&sizes, ctx.pixels_per_point());
        for (clip, entry) in asked {
            let (key, send) = (StripKey::of(entry, height), own.send.clone());
            own.keys.insert(clip, key);
            // Nobody listens once the app is gone.
            let deliver = move |made| drop(send.send(made));
            let from = (&own.stores, app.library.is_here(entry.id), None);
            let spawner = app.background.spawner();
            own.strips.want(key, &entry.video_path, (&spawner, deliver), from);
        }
        let keys: Vec<StripKey> = own.keys.values().copied().collect();
        own.strips.keep_only(&keys, own.tick);
    }
}

/// Before anything is drawn: the players as they are in this frame, one of all that plays.
pub fn begin(app: &mut App, ctx: &Context) {
    let own = &mut app.players;
    own.rows.begin(ctx);
    own.player.update();
    own.drops_what_is_over();
    if let (PlayerState::Failed(_), Some(open)) = (own.player.state(), &mut own.open) {
        // The next click has it try again.
        open.plays = false;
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
    let is_left = own.open.as_ref().is_some_and(|open| open.is_new) && own.drops_what_is_over();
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
    if let Some(open) = own.open.as_mut().filter(|open| open.is_new)
        && let Some(one) = own.all.get(&open.name)
    {
        open.is_new = false;
        open.file = File::of(&app.library, one.clip);
        // One that is gone fails with the player's own words for it.
        let video = open.file.as_ref().map(|file| file.path.clone()).unwrap_or_default();
        own.player.open(&video);
        own.player.seek(one.at);
        ctx.request_repaint();
    }
    own.marks();
    if let Some(Listening { volume, muted }) = own.heard.take() {
        let playback = Playback { volume, muted, ..app.stage.editor().playback() };
        app.stage.set_playback(playback);
    }
    Rows::end(app, ctx);
}

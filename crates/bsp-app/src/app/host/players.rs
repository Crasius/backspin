//! The clips that play in views of add-ons ([`ui_view::Players`]).
//!
//! - **One plays.** All of them share one player, which is empty until the user has one of them do something:
//!   then it opens that one's clip. What a view says opens nothing. The one before it stays at its time, as a
//!   still. The clip viewer has a player of its own; of two that play, the one that began last goes on
//!   ([`begin`]).
//! - **What the view says** of the open one holds while it plays: the part that repeats, what is heard.
//! - **Its file** is looked up after the frame ([`end`]): while a page is drawn, the library is the page's.
//! - **It ends** with the first frame that does not draw its view, and when its clip is deleted. A stage of an
//!   add-on and the clip viewer pause it as they open.
//! - **How loud** is the user's own level in the clip viewer, which changes with this one.
//!
//! **Bound:** one decoder, a time for each player on the page, and the rows of pictures of the clips on it in
//! [`ui_editor::strips::HOT_BUDGET`]. A page without players holds none of it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use backspin_contract::clip::{ClipId, Span, millis};
use backspin_contract::op::Track;
use backspin_contract::view::{Played, PlayerNow, Steer};
use bsp_model::clip::AudioTrackKind;
use bsp_model::ids;
use bsp_model::time::{Clock, TimeSpan};
use egui::{Context, CornerRadius, Id, Rect, Ui};
use ui_editor::Playback;
use ui_editor::strips::{self, Made, Stores, StripKey, Strips};
use ui_player::{Env, Listening, Place, Player, PlayerState, Sound, Speed};
use ui_view::{Film, Level, Players, Strip, Whose};

use super::library_id;
use crate::app::App;

/// What a view shows and about what, and what it calls its player.
type Name = (Id, String);

/// A step in a clip that is not open yet: how long a picture is there.
const PICTURE: f64 = 1.0 / 60.0;

/// One of the players on the page.
struct One {
    clip: ClipId,
    /// Where it stands; the open one has a newer time once its clip is there.
    at: TimeSpan,
    speed: Speed,
    /// How often the user took it somewhere ([`PlayerNow::jumps`]).
    jumps: u32,
}

impl One {
    fn new(own: &Played) -> Self {
        Self { clip: own.clip, at: span(own.at.secs()), speed: Speed::NORMAL, jumps: 0 }
    }

    /// The time of its still; at the start it is the clip's own picture.
    fn still(&self) -> Option<Span> {
        (self.at > TimeSpan::ZERO).then(|| millis(self.at.as_millis()))
    }

    fn now(&self) -> PlayerNow {
        let speed = self.speed.times();
        PlayerNow { at: self.at.as_secs_f64(), jumps: self.jumps, speed, ..PlayerNow::default() }
    }
}

/// The one that has the player.
struct Open {
    name: Name,
    /// Its clip is still to be looked up.
    is_new: bool,
    /// It plays as soon as it can.
    plays: bool,
    /// Its still until the first picture is there.
    still: Option<Span>,
    /// Where the user holds the playhead.
    held_at: Option<TimeSpan>,
}

/// The clip viewer, as it was in the frame before.
#[derive(Clone, Copy, Default)]
struct Viewer {
    is_open: bool,
    plays: bool,
}

pub struct ClipPlayers {
    player: Player,
    all: HashMap<Name, One>,
    open: Option<Open>,
    /// The views that were drawn in this frame.
    drawn: HashSet<Id>,
    rows: Rows,
    viewer: Viewer,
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
    /// Players with `sound` that read and keep their rows of pictures in `stores`.
    pub fn new(ctx: &Context, clock: Arc<dyn Clock>, sound: Sound, stores: Stores) -> Self {
        Self {
            player: Player::new(Env::new(ctx, clock, sound), Place::Within),
            all: HashMap::new(),
            open: None,
            drawn: HashSet::new(),
            rows: Rows::new(stores),
            viewer: Viewer::default(),
            heard: None,
        }
    }

    /// The one that plays stands still.
    pub fn pause(&mut self) {
        if let Some(open) = &mut self.open {
            open.plays = false;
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

    /// Whether anybody sees the window: while nobody does, the sound plays on and no picture is made.
    pub fn set_unseen(&mut self, is_unseen: bool) {
        self.player.set_unseen(is_unseen);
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

    /// The player is this one's from now on.
    fn takes(&mut self, name: &Name) {
        if !self.has_open(name) {
            self.close();
            let Some(one) = self.all.get(name) else { return };
            self.player.set_speed(one.speed);
            let still = one.still();
            let name = name.clone();
            self.open = Some(Open { name, is_new: true, plays: false, still, held_at: None });
        } else if matches!(self.player.state(), PlayerState::Failed(_))
            && let Some(open) = &mut self.open
        {
            // The user tries again.
            open.is_new = true;
        }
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
        let part = own.part().map(|(from, to)| (span(from), span(to)));
        self.player.set_stop(part.map(|(_, to)| to));
        self.hears(own);
        let is_beyond = own.is_beyond(self.player.position().as_secs_f64());
        let state = self.player.state();
        let Some(open) = &mut self.open else { return };
        let plays = std::mem::take(&mut open.plays);
        match (state, part) {
            (PlayerState::Ready | PlayerState::Ended, _) if plays => {
                if let Some((from, _)) = part.filter(|_| is_beyond) {
                    self.player.seek(from);
                }
                self.player.play();
            }
            // Around the end of the part.
            (PlayerState::Ended, Some((from, _))) => {
                self.player.seek(from);
                self.player.play();
            }
            (PlayerState::Playing, Some((from, _))) if is_beyond => self.player.seek(from),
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
    fn by_hand(&mut self, name: &Name, own: &Played, to: Steer) {
        self.takes(name);
        let plays = self.is_playing();
        let held_at = match to {
            Steer::Drag(at) => Some(self.within(own, at)),
            _ => None,
        };
        let Some(open) = &mut self.open else { return };
        if held_at.is_some() && held_at == open.held_at {
            // The hand rests.
            return;
        }
        open.held_at = held_at;
        match to {
            Steer::Play(true) => open.plays = !plays,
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
        let at = match to {
            Steer::GoTo(at) | Steer::Drag(at) => self.within(own, at),
            Steer::Step(pictures) if is_there => {
                self.player.step(pictures);
                return Some(self.player.position());
            }
            Steer::Step(pictures) => {
                let before = self.all.get(name)?.at.as_secs_f64();
                self.within(own, before + f64::from(pictures) * PICTURE)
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
}

impl Players for ClipPlayers {
    fn now(&mut self, whose: Whose<'_>) -> PlayerNow {
        let name = self.known(whose);
        let still = self.all.get(&name).map(One::now).unwrap_or_default();
        if !self.has_open(&name) {
            return still;
        }
        let mut at = still.at;
        if self.player.clip().is_some() {
            self.follow(whose.own);
            at = self.player.position().as_secs_f64();
        }
        let is_playing = self.is_playing();
        PlayerNow { at, is_playing, is_at_rest: !is_playing && self.player.is_at_rest(), ..still }
    }

    fn steer(&mut self, whose: Whose<'_>, to: Steer) {
        let name = self.known(whose);
        let is_open = self.has_open(&name);
        match to {
            Steer::Play(false) if !is_open => {}
            // Neither opens a clip.
            Steer::Speed(speed) => {
                let speed = Speed::of(speed);
                if let Some(one) = self.all.get_mut(&name) {
                    one.speed = speed;
                }
                if is_open {
                    self.player.set_speed(speed);
                }
            }
            Steer::Bring(at) => {
                let at = if is_open { self.within(whose.own, at) } else { span(at) };
                if let Some(one) = self.all.get_mut(&name) {
                    one.at = at;
                }
                if is_open {
                    self.player.seek(at);
                }
            }
            _ => self.by_hand(&name, whose.own, to),
        }
    }

    fn film(&mut self, ui: &mut Ui, whose: Whose<'_>, rect: Rect, corners: CornerRadius) -> Film {
        let name = self.known(whose);
        let Some(open) = self.open.as_ref().filter(|open| open.name == name) else {
            return Film::Still(self.all.get(&name).and_then(One::still));
        };
        if let PlayerState::Failed(reason) = self.player.state() {
            return Film::Fails(reason.sentence().to_owned());
        }
        self.player.show(ui, rect, corners);
        if self.player.shown().is_some() { Film::Shown } else { Film::Still(open.still) }
    }

    fn strip(&mut self, clip: ClipId) -> Strip {
        self.rows.of(clip)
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
        while let Ok((key, made)) = self.came.try_recv() {
            self.strips.arrived(ctx, key, made, self.tick);
        }
    }

    /// Has the rows of this frame's clips made, and lets the others go.
    fn end(app: &mut App, ctx: &Context) {
        let own = &mut app.players.rows;
        let height = strips::pixel_height(ctx.pixels_per_point());
        own.keys.clear();
        for clip in std::mem::take(&mut own.asked) {
            let entry = library_id(clip).and_then(|clip| app.library.entry(clip));
            let Some(entry) = entry else { continue };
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
    if let (PlayerState::Failed(_), Some(open)) = (own.player.state(), &mut own.open) {
        // The next click has it try again.
        open.plays = false;
    }
    let Playback { volume, muted, .. } = app.stage.editor().playback();
    let level = Listening { volume, muted };
    if own.player.listening() != level {
        own.player.set_listening(level);
    }
    let plays = app.stage.editor().player().state() == PlayerState::Playing;
    let now = Viewer { is_open: app.stage.is_open(), plays };
    let before = std::mem::replace(&mut own.viewer, now);
    let has_come = (now.is_open && !before.is_open) || (now.plays && !before.plays);
    if has_come {
        own.pause();
    } else if now.plays && own.is_playing() {
        own.viewer.plays = false;
        app.stage.pause();
    }
}

/// All is drawn: what nobody drew ends, and a clip the user began opens.
pub fn end(app: &mut App, ctx: &Context) {
    let own = &mut app.players;
    let drawn = std::mem::take(&mut own.drawn);
    if own.open.as_ref().is_some_and(|open| !drawn.contains(&open.name.0)) {
        own.close();
    }
    own.all.retain(|(view, _), _| drawn.contains(view));
    if let Some(open) = own.open.as_mut().filter(|open| open.is_new)
        && let Some(one) = own.all.get(&open.name)
    {
        open.is_new = false;
        let entry = library_id(one.clip).and_then(|clip| app.library.entry(clip));
        // One that is gone fails with the player's own words for it.
        let video = entry.map(|entry| entry.video_path.clone()).unwrap_or_default();
        own.player.open(&video);
        own.player.seek(one.at);
        ctx.request_repaint();
    }
    if let Some(Listening { volume, muted }) = own.heard.take() {
        let playback = Playback { volume, muted, ..app.stage.editor().playback() };
        app.stage.set_playback(playback);
    }
    Rows::end(app, ctx);
}

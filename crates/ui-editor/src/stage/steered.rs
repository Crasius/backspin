//! The page's own player for the views of add-ons on it ([`Steered`]).
//!
//! In a view on the page, the player of the open clip is this page's: there is no second one of it. It goes
//! where the views take it as it goes with the page's own controls, through the same intents
//! ([`super::act`]), once the page is drawn. Until then the views have what the frame began with, and what
//! they had it do.
//!
//! - **The players of other clips** are those of whoever draws the page. What a view has them do goes the same
//!   way: one click can have both do something, and the one it names last plays.
//! - **What a view says at its making** (a start, a part, the tracks) is not for this player: the clip, its
//!   kept part and its sound are the user's here.
//! - **Its picture** stands on the page already, and so does why it does not play. A view that shows it once
//!   more has the clip's still.
//! - **When the page is drawn** for them while the clip plays: where something they show of its time changes
//!   ([`super::marks`]). The playhead on a row of pictures goes on without the page.

use backspin_contract::clip;
use backspin_contract::view::{Played, PlayerNow, Steer};
use bsp_model::time::TimeSpan;
use egui::{CornerRadius, Id, Rect, Ui};
use ui_player::{Listening, PlayerState, Speed};
use ui_view::{Film, Level, Players, Run, Strip, Whose};

use super::act::Intent;
use super::marks::Playhead;
use super::{Editor, Tick};
use crate::logic::keys::Command;
use crate::strips::StripKey;

/// What the user had the player of another clip do.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Order {
    view: Id,
    key: String,
    own: Played,
    run: Option<Run>,
    to: Steer,
}

impl Order {
    fn new(whose: Whose<'_>, to: Steer) -> Self {
        let Whose { view, key, own, run } = whose;
        Self { view, key: key.to_owned(), own: own.clone(), run, to }
    }

    fn is_for(&self, whose: Whose<'_>) -> bool {
        (self.view, self.key.as_str()) == (whose.view, whose.key)
    }

    pub(super) fn goes_to(&self, players: &mut dyn Players) {
        let Self { view, key, own, run, to } = self;
        players.steer(Whose { view: *view, key, own, run: *run }, *to);
    }
}

/// Has a player that is `now` so do `to`, as far as that is known before it did.
fn done(now: &mut PlayerNow, to: Steer) {
    match to {
        Steer::PlayOrPause => now.is_playing = !now.is_playing,
        Steer::Play(is_on) => now.is_playing = is_on,
        Steer::Speed(speed) => now.speed = Speed::of(speed).times(),
        Steer::GoTo(at) | Steer::Pass(at) | Steer::Drag(at) => {
            (now.at, now.is_at_rest) = (at, false);
            now.is_playing &= !matches!(to, Steer::Drag(_));
            now.jumps = now.jumps.wrapping_add(1);
        }
        Steer::Step(_) => (now.is_playing, now.is_at_rest) = (false, false),
        Steer::Bring(at) => {
            now.at = at;
            now.brought = now.brought.wrapping_add(1);
        }
    }
}

/// The players of the views on the page in one frame (module doc).
pub(super) struct Steered<'a> {
    clip: Option<clip::ClipId>,
    now: PlayerNow,
    level: Level,
    strip: Strip,
    playhead: Option<Playhead>,
    /// What the views had the players do so far, in order.
    orders: Vec<Intent>,
    heard: Option<Level>,
    /// The times at which a view changes.
    changes: Vec<TimeSpan>,
    others: Option<&'a mut dyn Players>,
}

impl<'a> Steered<'a> {
    pub(super) fn of(editor: &mut Editor, tick: Tick, others: Option<&'a mut dyn Players>) -> Self {
        let Listening { volume, muted } = editor.player.listening();
        let session = editor.session.as_ref();
        let key = session.map(|session| StripKey::of(&session.entry, editor.strip_height));
        let strip = key.and_then(|key| editor.strips.drawn(&key, (tick.pass, tick.now)));
        let strip = strip.map(|own| Strip { cells: own.cells.clone(), aspect: own.aspect });
        let player = &editor.player;
        let now = PlayerNow {
            at: player.position_seen().as_secs_f64(),
            is_playing: player.state() == PlayerState::Playing,
            is_at_rest: player.is_at_rest(),
            jumps: player.jumps(),
            speed: player.speed().times(),
            ..PlayerNow::default()
        };
        Self {
            clip: session.map(|session| clip::ClipId(session.entry.id.as_u128())),
            now,
            level: Level { volume, is_muted: muted },
            strip: strip.unwrap_or_default(),
            playhead: session.map(|session| Playhead::of(player, session)),
            orders: Vec::new(),
            heard: None,
            changes: Vec::new(),
            others,
        }
    }

    fn is_own(&self, clip: clip::ClipId) -> bool {
        self.clip == Some(clip)
    }

    /// The page is drawn: what the views had the players do becomes its intents, in the same order. The
    /// players of the other clips, for whoever carries those out.
    pub(super) fn done(self, editor: &mut Editor) -> Option<&'a mut dyn Players> {
        editor.intents.extend(self.orders);
        editor.adds.changes = self.changes;
        if let Some(Level { volume, is_muted }) = self.heard {
            editor.intents.push(Intent::Listen(Listening { volume, muted: is_muted }));
        }
        self.others
    }
}

/// What the page's own player does for `to`; what a view says at its making is not for it.
fn intent(to: Steer) -> Option<Intent> {
    Some(match to {
        Steer::PlayOrPause => Intent::Command(Command::TogglePlay),
        Steer::Play(is_on) => Intent::Play(is_on),
        Steer::GoTo(at) => Intent::Seek(TimeSpan::from_secs_f64(at)),
        Steer::Pass(at) => Intent::Pass(TimeSpan::from_secs_f64(at)),
        Steer::Drag(at) => Intent::Scrub(TimeSpan::from_secs_f64(at)),
        Steer::Step(pictures) => Intent::Command(Command::Step(pictures.into())),
        Steer::Speed(speed) => Intent::Speed(Speed::of(speed)),
        Steer::Bring(_) => return None,
    })
}

impl Players for Steered<'_> {
    fn now(&mut self, whose: Whose<'_>) -> Option<PlayerNow> {
        if self.is_own(whose.own.clip) {
            return Some(self.now);
        }
        let mut now = self.others.as_mut()?.now(whose)?;
        for own in &self.orders {
            match own {
                Intent::Elsewhere(own) if own.is_for(whose) => done(&mut now, own.to),
                _ => {}
            }
        }
        Some(now)
    }

    fn steer(&mut self, whose: Whose<'_>, to: Steer) {
        if !self.is_own(whose.own.clip) {
            self.orders.push(Intent::Elsewhere(Order::new(whose, to)));
        } else if let Some(intent) = intent(to) {
            done(&mut self.now, to);
            self.orders.push(intent);
        }
    }

    fn watches(&mut self, whose: Whose<'_>, at: Vec<f64>) {
        if self.is_own(whose.own.clip) {
            self.changes.extend(at.into_iter().map(TimeSpan::from_secs_f64));
        } else if let Some(players) = &mut self.others {
            players.watches(whose, at);
        }
    }

    fn fault(&self, whose: Whose<'_>) -> Option<String> {
        let others = self.others.as_ref().filter(|_| !self.is_own(whose.own.clip))?;
        others.fault(whose)
    }

    fn waits(&self, whose: Whose<'_>) -> Option<String> {
        // Of the open clip the page says it.
        let others = self.others.as_ref().filter(|_| !self.is_own(whose.own.clip))?;
        others.waits(whose)
    }

    fn playhead(&mut self, whose: Whose<'_>, pixels: f32) -> Option<ui_view::Playhead> {
        if self.is_own(whose.own.clip) {
            return self.playhead.clone().map(Playhead::along);
        }
        self.others.as_mut()?.playhead(whose, pixels)
    }

    fn film(&mut self, ui: &mut Ui, whose: Whose<'_>, rect: Rect, corners: CornerRadius) -> Film {
        let is_own = self.is_own(whose.own.clip);
        let others = self.others.as_mut().filter(|_| !is_own);
        others.map_or(Film::Still(None), |players| players.film(ui, whose, rect, corners))
    }

    fn strip(&mut self, clip: clip::ClipId) -> Strip {
        if self.is_own(clip) {
            return self.strip.clone();
        }
        self.others.as_mut().map(|players| players.strip(clip)).unwrap_or_default()
    }

    fn level(&self) -> Level {
        self.heard.unwrap_or(self.level)
    }

    fn set_level(&mut self, level: Level) {
        self.heard = Some(level);
    }

    fn drawn(&mut self, view: Id) {
        if let Some(players) = &mut self.others {
            players.drawn(view);
        }
    }
}

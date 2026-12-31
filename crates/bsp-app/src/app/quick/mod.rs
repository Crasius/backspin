//! The quick settings: a popover under the recorder's state in the library head, which a click,
//! Enter or Space on the state opens: few settings, each edited in place with the Settings page's
//! own control.
//!
//! The head is two equal cards side by side, Replay buffer and Recording:
//!
//! - **Replay buffer**, the left card: a switch bound to the game in front's replay buffer, sent as
//!   `Command::ToggleReplayBuffer`, and one line under the name: "Keeps the last 2 minutes" (the
//!   game in front's effective Keep the last, in its control's words) while on, "Off" while off. It
//!   shows the user's choice at once, the card dimmed until the recorder's status says the same
//!   ([`Pending`]); a refusal (`CommandFailed`), a send that fails or no answer within
//!   [`ANSWER_BOUND`] puts the recorder's state back with a toast that says so. Without a game in
//!   front the card rests disabled, "Switches while a game runs": the recorder toggles only a
//!   running session. While a game the user switched off runs (the status's `switched_off`) and no
//!   other game is in front, the card's switch records that game again
//!   (`Command::SetGameRecording`), "Not recorded" under its name, through the same [`Pending`].
//! - **Recording**, the right card (quick start and stop of a long recording): the whole card is
//!   one button, "Start recording" with the record knob and "Click to start" while no long
//!   recording runs, "Stop recording" with the stop knob, the red edge and "12:34 · click to stop"
//!   after the red dot while one runs (the status's `RecorderState::Recording` and its time), sent
//!   as `Command::StartRecording` or `Command::StopRecording` of the one shown. It follows the
//!   recorder as the switch does, through the same [`Pending`], [`ANSWER_BOUND`] and refusal toast;
//!   one toggle waits at a time, so the other card rests disabled meanwhile. It is enabled exactly
//!   when the recorder would take the toggle: while its status names a game in front (the engine
//!   refuses a toggle without a game), else "Records while a game runs"; without a recorder it
//!   rests disabled.
//!
//! Under the head, from the top:
//! - **Games**: one tile per running game, each with its Steam header (Settings, Games) over its
//!   name, or the game sign on the plain fill without one; the switched-off game that runs has its
//!   tile too, its dot an empty ring, so a recognized game always shows. A tile picks the game
//!   whose settings the rows below show; the picked one wears the gallery's ring, the game in front
//!   is picked until the user picks another. The last tile is Add a game, which opens the gallery's
//!   dialog. No game running: one quiet line in the tiles' place beside the Add tile.
//! - **Rows**: "Applies to" (Only the picked game, or All games), then Record, Resolution, Frame
//!   rate, Quality, the bitrate or quality level, what an hour of play takes, Keep the last, the
//!   other apps' sound and the microphone (Off and the Audio page's list). Each is the Settings
//!   page's control for it, written through the page's commit (`ui_settings::quick`): saved at once
//!   and sent to the recorder. "Only" binds them to the picked game's effective values and writes
//!   its own; "All games" binds them to the defaults and writes those; a value of the game's own
//!   wears the accent dot. "Applies to" starts at Only whenever a game is picked, at each opening
//!   and at each tile (a change for every game made while believing it was the game's own is easy
//!   to miss); All games is a choice in the same dropdown. Without a running game the rows show and
//!   write the defaults.
//! - **The add-ons' rows** for the picked game (`Place::Quick`) follow, each named as the add-on
//!   names it, with the add-on's view in the control's place, once there is something to show.
//!   All of the popover is an area of add-ons too (`popover::Inside`).
//! - **The Apply bar**: while a change waits because it would restart a running game's replay
//!   buffer, the foot says what Apply does, with Undo and Apply, the pages' own hold. Closing the
//!   popover keeps the change waiting (the Settings pages show the same bar), and the state line in
//!   the head says so: nothing the user chose is lost or applied silently.
//! - **Storage** (`space`): one row per add-on that is on and says how much of its space is used,
//!   its name and "120 GB of 250 GB", or "Full. Clips stay on this PC." as a warning; a click opens
//!   its page. Without such an add-on nothing stands there.
//! - **All settings**: the one link left, to the picked game's Recording tab while "Only" is
//!   chosen, else Settings, Recording.
//!
//! The popover itself is `popover`. A navigation closes it; every control keeps it open.

pub(in crate::app) mod popover;
pub(in crate::app) mod space;

use std::borrow::Cow;
use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use bsp_i18n::{Text, t, text};
use bsp_ipc::{Command, Notice};
use bsp_model::game::GameId;
use bsp_model::stats::RecorderState;
use bsp_model::time::TimeSpan;
use egui::{Context, Response, TextureHandle, Ui};
use ui_settings::logic::lists::{KEEP_SECS, span_choices};
use ui_settings::quick::{
    Microphones, Scope, apply_held, game_art, held, is_held, microphones_for, open_add_game,
    open_game, set_microphone, undo_held,
};
use ui_settings::{GameTab, RecorderLink, Section, SettingsPage};
use ui_view::{Added, Painter, Places};
use ui_widgets::feedback::status_line::{Dot, StatusLine};

use self::space::SpaceRow;
use super::App;
use super::addons::ui::places;
use super::host::parts::AppParts;
use super::link::{LinkState, Status};
use super::nav::Page;

/// How long the switch waits for the recorder's status to follow it, in seconds (our own
/// number: the recorder sends a status at least once a second while a game runs).
pub const ANSWER_BOUND: f64 = 5.0;

/// The state line's words while a change waits for Apply.
pub const WAITS: Text = text!("quick.waits");

/// What the popover asked of the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// The switch, with the state the user wants.
    Toggle(bool),
    /// The switch while only a switched-off game runs: record it again.
    RecordGame(GameId),
    /// The Recording card: true starts a long recording, false stops it.
    Record(bool),
    /// A tile: the game whose settings the rows show.
    Pick(GameId),
    AddGame,
    /// "Applies to": true for Only the picked game, false for All games.
    Only(bool),
    /// The microphone list's entry.
    Microphone(usize),
    Apply,
    Undo,
    /// A storage's row: its page.
    Storage(String),
    AllSettings,
}

/// What a toggle switches: the replay buffer, a long recording, or the recording of the
/// switched-off game that runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Buffer,
    Recording,
    Game,
}

impl Switch {
    /// The commands the switches send, which name a refusal of one of them.
    fn commands() -> [Command; 3] {
        let game = Command::SetGameRecording { game: GameId::new(""), record: true };
        [Command::ToggleReplayBuffer, Command::StartRecording, game]
    }

    /// The toast's sentence when it did not follow the user's `wanted` state for `why`.
    fn failed(self, wanted: bool, why: &str) -> String {
        match (self, wanted) {
            (Self::Buffer, _) => t!("quick.failed.buffer", why),
            (Self::Recording, true) => t!("quick.failed.start", why),
            (Self::Recording, false) => t!("quick.failed.stop", why),
            (Self::Game, _) => t!("quick.failed.game", why),
        }
    }
}

/// A toggle the recorder has not followed yet; one waits at a time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::app) struct Pending {
    switch: Switch,
    wanted: bool,
    since: f64,
}

/// The popover's state between frames.
#[derive(Default)]
pub struct Quick {
    /// Open, and whether the keyboard opened it (its first control takes the focus).
    open: Option<bool>,
    pub(in crate::app) pending: Option<Pending>,
    /// The tile the user picked while it is open; `None` follows the game in front.
    picked: Option<GameId>,
    /// "All games" chosen while it is open; false, "Only `<game>`", at each opening and pick.
    all: bool,
    /// The add-ons with a storage row while it is open (`space`).
    pub(in crate::app) spaces: Vec<String>,
}

impl Quick {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Closes it with all that add-ons have in it; the next opening starts at the game in front and
    /// Only that game.
    fn close(&mut self, ctx: &Context, places: &Places) {
        if self.open.take().is_some() {
            places.left_area(popover::QUICK);
        }
        self.picked = None;
        self.all = false;
        popover::hide(ctx);
    }
}

/// What a running game's tile says of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileState {
    /// In front, with its replay buffer on or off.
    Front { buffering: bool },
    /// In the background, its replay buffer kept or off.
    Behind { buffering: bool },
    /// The user switched it off: it runs, recognized, and records nothing.
    Off,
}

/// A running game's tile.
pub struct Tile {
    pub game: GameId,
    pub name: String,
    pub state: TileState,
    /// The game whose settings the rows show.
    pub is_picked: bool,
    pub art: Option<TextureHandle>,
}

/// The Recording card's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recording {
    /// A long recording runs, or the user just asked for one.
    pub is_on: bool,
    /// How long the running recording runs, from the recorder's status.
    pub elapsed: Option<TimeSpan>,
}

/// What one frame of the popover shows.
pub struct Facts {
    /// The switch: `None` while no game is in front.
    pub buffer: Option<bool>,
    /// The switched-off game that runs while no game is in front: the switch records it again.
    pub off: Option<GameId>,
    /// The game in front's Keep the last in its control's words ("2 minutes"); `None` while no
    /// game is in front.
    pub keeps: Option<String>,
    /// The Recording card: `None` while the recorder would refuse the toggle.
    pub recording: Option<Recording>,
    /// The toggle that waits for the recorder, dimmed until it follows.
    pub pending: Option<Switch>,
    pub tiles: Vec<Tile>,
    /// The line in the tiles' place without one.
    pub quiet: &'static str,
    /// The picked game and its name; `None` without a running game.
    pub game: Option<(GameId, String)>,
    pub only: bool,
    pub microphones: Microphones,
    /// What Apply does, while a change waits.
    pub held: Option<String>,
    pub spaces: Vec<SpaceRow>,
    /// The add-ons with a row for the picked game.
    pub own: Vec<Rc<Added>>,
}

impl Facts {
    /// The name of `game` as its tile shows it, else its id.
    pub fn name_of(&self, game: &GameId) -> String {
        let tile = self.tiles.iter().find(|tile| tile.game == *game);
        tile.map_or_else(|| game.as_str().to_owned(), |tile| tile.name.clone())
    }

    /// Whose values the rows show and write.
    pub fn scope(&self) -> Scope<'_> {
        Scope { game: self.game.as_ref().map(|(game, _)| game), only: self.only }
    }
}

/// The game in front and whether its replay buffer runs, from the recorder's last status.
fn front(status: Option<&Status>) -> Option<(&GameId, bool)> {
    let state = &status?.state;
    let is_on = match state {
        RecorderState::WaitingForGame => return None,
        RecorderState::Idle { .. } => false,
        RecorderState::Buffering { .. } => true,
        RecorderState::Recording { buffering, .. } => *buffering,
    };
    Some((state.game()?, is_on))
}

/// Whether a long recording runs and for how long, from the recorder's last status; `None`
/// while no game is in front, when the recorder refuses the toggle.
fn recording(status: Option<&Status>) -> Option<(bool, Option<TimeSpan>)> {
    match &status?.state {
        RecorderState::WaitingForGame => None,
        RecorderState::Idle { .. } | RecorderState::Buffering { .. } => Some((false, None)),
        RecorderState::Recording { elapsed, .. } => Some((true, Some(*elapsed))),
    }
}

/// The switched-off game the recorder sees while no game is in front (module doc, Replay
/// buffer).
fn off(status: Option<&Status>) -> Option<&GameId> {
    front(status).is_none().then(|| status?.switched_off.as_ref()).flatten()
}

/// Whether the recorder's last status shows `switch` on; `None` while it cannot switch.
fn is_on(status: Option<&Status>, switch: Switch) -> Option<bool> {
    match switch {
        Switch::Buffer => front(status).map(|(_, is_on)| is_on),
        Switch::Recording => recording(status).map(|(is_on, _)| is_on),
        // On once the recorder no longer sees a switched-off game: it records it.
        Switch::Game => status.map(|status| status.switched_off.is_none()),
    }
}

/// The running games as (game, in front, buffering), the game in front alone when the status
/// lists none; then the switched-off game that runs, in front of nothing and buffering nothing
/// (module doc, Games).
fn runs(status: Option<&Status>) -> Vec<(GameId, bool, bool)> {
    let front = front(status);
    let in_front = front.map(|(game, _)| game);
    let mut runs: Vec<(GameId, bool, bool)> = match status {
        Some(status) if !status.running.is_empty() => status
            .running
            .iter()
            .map(|run| (run.game.clone(), Some(&run.game) == in_front, run.buffering))
            .collect(),
        _ => front.into_iter().map(|(game, is_on)| (game.clone(), true, is_on)).collect(),
    };
    if let Some(off) = status.and_then(|status| status.switched_off.as_ref())
        && !runs.iter().any(|run| run.0 == *off)
    {
        runs.push((off.clone(), false, false));
    }
    runs
}

/// The game whose settings the rows show among `runs`: the tile the user picked, else the game in
/// front.
fn picked(quick: &Quick, runs: &[(GameId, bool, bool)]) -> Option<GameId> {
    let picked = quick.picked.as_ref().filter(|picked| runs.iter().any(|run| run.0 == **picked));
    let front = || runs.iter().find(|run| run.1).or(runs.first());
    picked.or_else(|| front().map(|run| &run.0)).cloned()
}

/// Whose values the rows of this frame show and write, and the picked game.
fn scope_of(app: &App) -> (Option<GameId>, bool) {
    let game = picked(&app.quick, &runs(app.link.status()));
    let only = !app.quick.all && game.is_some();
    (game, only)
}

/// The facts of this frame (module doc).
fn facts(app: &mut App, ctx: &Context) -> Facts {
    let status = app.link.status();
    let front = front(status).map(|(game, is_on)| (game.clone(), is_on));
    let off_game = off(status).cloned();
    let switched_off = status.and_then(|status| status.switched_off.clone());
    let runs = runs(status);
    let picked = picked(&app.quick, &runs);
    let tiles = runs
        .into_iter()
        .map(|(id, is_front, buffering)| Tile {
            name: app.words.games.name_of(&id).to_owned(),
            art: game_art(&mut app.settings, ctx, &id),
            is_picked: picked.as_ref() == Some(&id),
            state: match (switched_off.as_ref() == Some(&id), is_front) {
                (true, _) => TileState::Off,
                (false, true) => TileState::Front { buffering },
                (false, false) => TileState::Behind { buffering },
            },
            game: id,
        })
        .collect();
    let quiet = if *app.link.state() == LinkState::Connected {
        t!("quick.no_game")
    } else {
        t!("state.offline")
    };
    let pending = app.quick.pending;
    let wanted = |switch| pending.filter(|p| p.switch == switch).map(|p| p.wanted);
    let recording = recording(status).map(|(is_on, elapsed)| Recording {
        is_on: wanted(Switch::Recording).unwrap_or(is_on),
        elapsed: elapsed.filter(|_| wanted(Switch::Recording).is_none_or(|wanted| wanted)),
    });
    let game = picked.map(|game| {
        let name = app.words.games.name_of(&game).to_owned();
        (game, name)
    });
    let only = !app.quick.all && game.is_some();
    let scope = Scope { game: game.as_ref().map(|(game, _)| game), only };
    let keeps = front.as_ref().map(|(game, _)| {
        let length = app.settings.settings().for_game(game).recording.replay_buffer;
        span_choices(&KEEP_SECS, length).current
    });
    Facts {
        own: {
            let about = about(game.as_ref());
            let game = game.as_ref().map(|(game, _)| game.as_str());
            let places = &app.host.places;
            let mut own = places.at(&Place::Quick, game);
            // Among others in an add-on's own quick settings, that one asks them.
            if !places.has_moved(popover::QUICK, game, &about) {
                own.retain(|own| {
                    let shows = places.show(own, About::None);
                    shows.is_some_and(|shows| *shows != Content::Nothing)
                });
            }
            own
        },
        spaces: space::rows(app),
        buffer: front.as_ref().map(|(_, is_on)| wanted(Switch::Buffer).unwrap_or(*is_on)),
        off: off_game,
        keeps,
        recording,
        pending: pending.map(|pending| pending.switch),
        tiles,
        quiet,
        microphones: microphones_for(&app.settings, scope),
        held: held(&app.settings),
        game,
        only,
    }
}

/// The state button `owner` of this frame: its click opens or closes the popover, which then draws
/// under it; what the user asked of it. `ui` is the page's.
pub fn show(app: &mut App, ui: &Ui, owner: Option<&Response>) -> Option<Asked> {
    let ctx = ui.ctx();
    let Some(owner) = owner else {
        app.quick.close(ctx, &app.host.places);
        return None;
    };
    if owner.clicked() {
        if app.quick.is_open() {
            app.quick.close(ctx, &app.host.places);
        } else {
            // Enter or Space on the focused state: no pointer clicked.
            app.quick.open = Some(!ctx.input(|input| input.pointer.any_click()));
            app.quick.spaces = space::at_opening(app);
        }
    }
    let by_keyboard = app.quick.open?;
    let facts = facts(app, ctx);
    let about = about(facts.game.as_ref());
    let mut parts = AppParts::new(&app.library);
    let painter = Painter::new(&app.host.places, &mut app.pictures, &mut parts)
        .with_players(&mut app.players);
    let settings = &mut app.settings;
    let mut inside =
        popover::Inside { facts: &facts, settings, about: &about, by_keyboard, asked: None };
    let is_closed = popover::show(ui, owner, &mut inside, &mut painter.of_area(popover::QUICK));
    let asked = inside.asked;
    let done = parts.done();
    app.quick.open = Some(false);
    if is_closed || done.is_closed {
        app.quick.close(ctx, &app.host.places);
    }
    super::host::parts::run(app, ctx, done);
    asked
}

/// What the quick settings are about: the game that runs.
fn about(game: Option<&(GameId, String)>) -> About {
    game.map_or(About::None, |(game, _)| About::Game(game.as_str().to_owned()))
}

/// The head's state line: `line`, or while a change waits for Apply the same line saying so
/// with the warning ring (module doc, The Apply bar).
pub fn state_line<'a>(line: &'a StatusLine, settings: &SettingsPage) -> Cow<'a, StatusLine> {
    if !is_held(settings) {
        return Cow::Borrowed(line);
    }
    Cow::Owned(StatusLine {
        lead: line.lead.clone(),
        rest: format!("{}{WAITS}", line.rest),
        dot: Dot::Warning,
    })
}

/// The recorder's news for the toggle that waits: a refusal of a toggle; and every pass,
/// whether the status followed it or the wait ran out.
pub fn follow(app: &mut App, ctx: &Context, refused: Option<&str>) {
    let Some(pending) = app.quick.pending else { return };
    let now = ctx.input(|input| input.time);
    if is_on(app.link.status(), pending.switch) == Some(pending.wanted) {
        app.quick.pending = None;
        return;
    }
    let failure = match refused {
        Some(reason) => Some(pending.switch.failed(pending.wanted, reason)),
        None if now - pending.since >= ANSWER_BOUND => {
            Some(pending.switch.failed(pending.wanted, t!("quick.no_answer")))
        }
        None => None,
    };
    if let Some(sentence) = failure {
        app.quick.pending = None;
        app.toasts.warning(now, sentence, None);
        return;
    }
    let left = ANSWER_BOUND - (now - pending.since);
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.0)));
}

/// The refusal of a toggle (the replay buffer's or the recording's) among the recorder's
/// notices, if `notice` is one. One toggle waits at a time, so it is that one's.
pub fn refusal(notice: &Notice) -> Option<&str> {
    let Notice::CommandFailed { what, reason } = notice else { return None };
    Switch::commands().iter().any(|command| command.is_named(what)).then_some(reason)
}

/// Sends `command`, the toggle of `switch` towards `wanted`; it waits for the recorder (module
/// doc).
fn toggle(app: &mut App, (switch, command): (Switch, Command), wanted: bool, now: f64) {
    match RecorderLink::send(&app.link, &command) {
        Ok(()) => app.quick.pending = Some(Pending { switch, wanted, since: now }),
        Err(error) => app.toasts.warning(now, switch.failed(wanted, &error.to_string()), None),
    }
}

/// Carries out what the popover asked (module doc).
pub fn run(app: &mut App, ctx: &Context, asked: Asked) {
    let now = ctx.input(|input| input.time);
    let page = match asked {
        Asked::Toggle(wanted) => {
            return toggle(app, (Switch::Buffer, Command::ToggleReplayBuffer), wanted, now);
        }
        Asked::RecordGame(game) => {
            let command = Command::SetGameRecording { game, record: true };
            return toggle(app, (Switch::Game, command), true, now);
        }
        Asked::Record(wanted) => {
            // The one the card showed; when it is over meanwhile, the recorder does nothing.
            let shown = app.link.status().and_then(|status| status.state.recording());
            let command = match shown.filter(|_| !wanted) {
                Some(id) => Command::StopRecording { id },
                None if wanted => Command::StartRecording,
                None => return,
            };
            return toggle(app, (Switch::Recording, command), wanted, now);
        }
        Asked::Pick(game) => {
            app.quick.picked = Some(game);
            app.quick.all = false;
            return;
        }
        Asked::Only(only) => {
            app.quick.all = !only;
            return;
        }
        Asked::Microphone(pick) => {
            let (game, only) = scope_of(app);
            let scope = Scope { game: game.as_ref(), only };
            set_microphone(&mut app.settings, scope, pick, now);
            return;
        }
        Asked::Apply => {
            apply_held(&mut app.settings, now);
            return;
        }
        Asked::Undo => {
            undo_held(&mut app.settings);
            return;
        }
        Asked::Storage(id) => {
            app.quick.close(ctx, &app.host.places);
            places::open(app, ctx, &id);
            return;
        }
        Asked::AddGame => open_add_game(&mut app.settings, ctx),
        Asked::AllSettings => match scope_of(app) {
            (Some(game), true) => open_game(&mut app.settings, &game, GameTab::Recording),
            _ => app.settings.open(Section::Recording),
        },
    };
    app.quick.close(ctx, &app.host.places);
    app.stage.close();
    app.settings_query.clear();
    app.section = page;
    app.history.open(Page::Settings(page));
}

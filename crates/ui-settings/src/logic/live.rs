//! What a change does to the games that run right now, and the one change that waits for the user:
//! a restart of their replay buffers.
//!
//! **The games.** The recorder's status names the game that holds the capture and lists every
//! running game, one run each. [`Live`] follows the holder and every other game whose replay buffer
//! is live (`RunningGame::buffering`, a parked one included), since a restart of any of them
//! empties what its buffer holds ([`live_games`]). The holder comes first; the page's texts name it
//! as the game that runs.
//!
//! **Notes.** While the recorder's status names a game, [`Live`] compares each followed game's
//! effective settings (`Settings::for_game`) before and after the user's changes, field by field
//! (`GameField::change`), and a changed row says what its class does ([`Note`]): "Applies from the
//! next use", "Applies now", "Restarts the replay buffer". A game's page shows that game's notes; a
//! default page the note of the first followed game the change touches, a note that waits before
//! one that does not. "Before" is the settings as they were when the user came to the page or a
//! game started or stopped, so a note stays beside its row while the user looks at it; the capture
//! moving to another running game changes no note. A change that is no change for a followed game
//! (a default it does not follow, another game's own value) has no note.
//!
//! **One saving model.** Every change is saved at once and the recorder applies it, on the default
//! pages and on a game's page alike. The one exception protects what the replay buffers hold:
//! while games run, a change that restarts the pipeline of any of them (`ChangeClass::Restart`) is
//! held. The file then keeps the recording and audio defaults, the GPU and every followed game's
//! own values as the recorder last got them ([`Live::to_write`]); every other setting, other
//! games' own values included, is still saved at once. The page shows the held values with their
//! note and a bar that says what Apply does and to which games ([`Live::held_games`]), with Undo.
//! Recording and audio changes made during the hold wait with it ([`Note::Waits`]), because the
//! file holds those sections as one. Apply saves everything; Undo takes the held changes back; a
//! game that stops ends its part of the hold, and a hold no game is left in, or a recorder that
//! goes, saves, since nothing is left to restart. A hold nobody ended when the app closes was
//! never written: it is dropped, as Undo would.
//!
//! **A higher bitrate may restart too.** The model calls every rate change live, and a lower
//! bitrate is. A bitrate above the level the running stream was opened with is refused by the
//! encoder, and the recorder then restarts the pipeline. Nobody outside the encoder knows that
//! level, so every raise of the bitrate the budgets plan with ([`raises_bitrate`]) is held like a
//! restart, with the note "May restart the replay buffer" ([`Note::MayRestart`],
//! [`Hold::MayRestart`]). Constant quality plans with its most, which NVENC opens the level for, so
//! the switch from a lower bitrate to it is such a raise.

use bsp_i18n::t;
use bsp_model::control::RunningGame;
use bsp_model::game::GameId;
use bsp_model::settings::{ChangeClass, GameField, Settings, change_class};

/// What a row says of its changed value while its game runs (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// What the running pipeline does with the change.
    Class(ChangeClass),
    /// A higher bitrate: it waits for Apply, since the encoder may refuse it (module doc).
    MayRestart,
    /// Saved with the restart that waits for Apply.
    Waits,
}

/// What Apply does to the followed games' replay buffers while changes wait (module doc); the
/// sure restart ranks above the possible one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hold {
    /// Only a higher bitrate waits.
    MayRestart,
    /// A change of the restart class waits.
    Restarts,
}

/// Whether `new` plans with a higher bitrate than `old` has in force (module doc). Both are a
/// game's effective settings. Another quality level is no raise. A preset's own rate follows a
/// picture this does not know: two presets compare on the same one, and anything else is a raise
/// unless it stays under the least the preset may run at.
pub fn raises_bitrate(old: &Settings, new: &Settings) -> bool {
    let (old, new) = (&old.recording, &new.recording);
    let in_force = match new.preset() {
        Some(_) => old.planned_bitrate(),
        None => old.least_bitrate(),
    };
    new.planned_bitrate() > in_force
}

/// The games [`Live`] follows (module doc, The games): `holder` first, then every other game of
/// `running` whose replay buffer is live.
pub fn live_games(holder: Option<&GameId>, running: &[RunningGame]) -> Vec<GameId> {
    let others = running.iter().filter(|run| run.buffering && Some(&run.game) != holder);
    holder.into_iter().chain(others.map(|run| &run.game)).cloned().collect()
}

impl Note {
    pub fn label(self) -> &'static str {
        match self {
            Self::Class(class) => class.label(),
            Self::MayRestart => t!("live.may_restart"),
            Self::Waits => t!("live.waits"),
        }
    }

    /// Whether the note warns: the change is not applied yet.
    pub const fn is_pending(self) -> bool {
        matches!(self, Self::Waits | Self::MayRestart | Self::Class(ChangeClass::Restart))
    }
}

/// The running games and what the user's changes do to them (module doc).
#[derive(Clone, Debug)]
pub struct Live {
    /// The followed games, the holder first (module doc, The games).
    games: Vec<GameId>,
    /// The settings the notes compare with.
    since: Settings,
    /// What the file gets: the draft, or the draft without the held changes.
    applied: Settings,
    notes: Vec<(GameId, GameField, Note)>,
    gpu: Option<Note>,
    /// The games whose buffer Apply restarts, or may restart, while changes wait, each with what
    /// Apply does to it.
    held: Vec<(GameId, Hold)>,
}

impl Live {
    /// No game runs and `settings` are the file's.
    pub fn new(settings: &Settings) -> Self {
        Self {
            games: Vec::new(),
            since: settings.clone(),
            applied: settings.clone(),
            notes: Vec::new(),
            gpu: None,
            held: Vec::new(),
        }
    }

    /// The game that holds the capture, as the recorder's last status named it.
    pub fn running(&self) -> Option<&GameId> {
        self.games.first()
    }

    /// Whether changes wait for Apply or Undo.
    pub const fn is_held(&self) -> bool {
        !self.held.is_empty()
    }

    /// What Apply does to the replay buffers, while changes wait: the sure restart of any game
    /// ranks above a possible one.
    pub fn hold(&self) -> Option<Hold> {
        self.held.iter().map(|(_, hold)| *hold).max()
    }

    /// The games whose replay buffer Apply restarts, or may restart, the holder first, each with
    /// what Apply does to it.
    pub fn held_games(&self) -> &[(GameId, Hold)] {
        &self.held
    }

    /// The settings to save: the draft, without the held changes while a restart waits.
    pub const fn to_write(&self) -> &Settings {
        &self.applied
    }

    /// The note of `field` (module doc, Notes): on `game`'s page, or on a default page for none.
    pub fn note(&self, game: Option<&GameId>, field: GameField) -> Option<Note> {
        let mut notes = self
            .notes
            .iter()
            .filter(|(noted, at, _)| *at == field && game.is_none_or(|game| game == noted))
            .map(|(_, _, note)| *note);
        let first = notes.next()?;
        if first.is_pending() {
            return Some(first);
        }
        Some(notes.find(|note| note.is_pending()).unwrap_or(first))
    }

    /// The note of the graphics card, which every game shares.
    pub const fn gpu_note(&self) -> Option<Note> {
        self.gpu
    }

    /// The recorder's status names `games` ([`live_games`]). `None` when that is the same status;
    /// otherwise whether the settings to save changed, since a game that left ends its part of
    /// the hold. A game that came or left starts the notes over; a new holder among the same
    /// games only reorders them, so the notes stay beside their rows (module doc, Notes).
    pub fn set_running(&mut self, games: Vec<GameId>, draft: &Settings) -> Option<bool> {
        if self.games == games {
            return None;
        }
        let is_same_set =
            self.games.len() == games.len() && games.iter().all(|game| self.games.contains(game));
        self.games = games;
        if !is_same_set {
            self.since.clone_from(&self.applied);
        }
        Some(self.changed(draft))
    }

    /// The user changed `draft`: holds or releases, and renews the notes. True when the settings to
    /// save changed.
    pub fn changed(&mut self, draft: &Settings) -> bool {
        let before = self.applied.clone();
        if self.games.is_empty() {
            self.applied.clone_from(draft);
            self.held.clear();
            self.notes.clear();
            self.gpu = None;
            return self.applied != before;
        }
        self.held = self
            .games
            .iter()
            .filter_map(|game| {
                let (new, in_force) = (draft.for_game(game), self.applied.for_game(game));
                let hold = if change_class(&in_force, &new) == Some(ChangeClass::Restart) {
                    Some(Hold::Restarts)
                } else {
                    raises_bitrate(&in_force, &new).then_some(Hold::MayRestart)
                };
                hold.map(|hold| (game.clone(), hold))
            })
            .collect();
        if self.is_held() {
            self.applied = held(draft, &self.applied, &self.games);
        } else {
            self.applied.clone_from(draft);
        }
        self.notes.clear();
        for game in &self.games {
            let new = draft.for_game(game);
            let (applied, since) = (self.applied.for_game(game), self.since.for_game(game));
            let is_raise = raises_bitrate(&applied, &new);
            self.notes.extend(GameField::ALL.iter().filter_map(|&field| {
                let note = match field.change(&applied, &new) {
                    Some(ChangeClass::Restart) => Note::Class(ChangeClass::Restart),
                    Some(_) if field == GameField::RateControl && is_raise => Note::MayRestart,
                    Some(_) => Note::Waits,
                    None => Note::Class(field.change(&since, &new)?),
                };
                Some((game.clone(), field, note))
            }));
        }
        let waits = self.applied.general.gpu != draft.general.gpu;
        self.gpu = waits.then_some(Note::Class(ChangeClass::Restart));
        self.applied != before
    }

    /// Apply: the held changes are saved, and the notes start over.
    pub fn apply(&mut self, draft: &Settings) {
        self.applied.clone_from(draft);
        self.since.clone_from(draft);
        self.held.clear();
        self.notes.clear();
        self.gpu = None;
    }

    /// Undo: the settings without the held changes, for the page to show again.
    pub fn undone(&self) -> Settings {
        self.applied.clone()
    }

    /// The user came to a page: the notes compare with the settings as they are saved now.
    pub fn rebase(&mut self, draft: &Settings) {
        self.since.clone_from(&self.applied);
        self.changed(draft);
    }
}

/// The file while a restart waits (module doc): `draft` with the recording and audio defaults,
/// the GPU and the own values of every game of `games` as `applied` has them.
fn held(draft: &Settings, applied: &Settings, games: &[GameId]) -> Settings {
    let mut file = draft.clone();
    file.recording = applied.recording;
    file.audio.clone_from(&applied.audio);
    file.general.gpu.clone_from(&applied.general.gpu);
    for game in games {
        match applied.per_game.get(game) {
            Some(own) => *file.per_game.add(game) = own.clone(),
            None => {
                file.per_game.remove(game);
            }
        }
    }
    file.normalized()
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::{OutputResolution, RateControl, RatePreset};
    use bsp_model::time::TimeSpan;
    use bsp_model::units::Bitrate;

    use super::*;

    fn game() -> GameId {
        GameId::new("the-finals")
    }

    fn kovaaks() -> GameId {
        GameId::new("kovaaks")
    }

    fn running(settings: &Settings) -> Live {
        let mut live = Live::new(settings);
        assert_eq!(live.set_running(vec![game()], settings), Some(false));
        live
    }

    fn run(game: GameId, buffering: bool, parked: bool) -> RunningGame {
        RunningGame { game, pid: 7, buffering, parked }
    }

    #[test]
    fn the_holder_and_every_other_live_buffer_are_followed() {
        let finals = game();
        let runs = [run(finals.clone(), true, false), run(kovaaks(), true, true)];
        assert_eq!(live_games(Some(&finals), &runs), [game(), kovaaks()]);
        let released = [run(finals.clone(), true, false), run(kovaaks(), false, true)];
        assert_eq!(
            live_games(Some(&finals), &released),
            [game()],
            "a released buffer holds nothing"
        );
        assert_eq!(live_games(Some(&finals), &[]), [game()], "an older recorder lists none");
        assert_eq!(live_games(None, &[]), Vec::<GameId>::new());
    }

    #[test]
    fn a_change_has_a_note_per_class_only_while_a_game_runs() {
        let mut draft = Settings::default();
        let mut live = Live::new(&draft);
        draft.recording.cursor = !draft.recording.cursor;
        assert!(live.changed(&draft), "saved at once");
        assert_eq!(live.note(None, GameField::Cursor), None, "no game runs");
        let mut live = running(&draft);
        draft.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(5));
        draft.recording.short_clip_length = TimeSpan::from_secs(10);
        assert!(live.changed(&draft));
        let live_note = Some(Note::Class(ChangeClass::Live));
        assert_eq!(live.note(None, GameField::RateControl), live_note);
        assert_eq!(live.note(Some(&game()), GameField::RateControl), live_note);
        let next_use = Some(Note::Class(ChangeClass::NextUse));
        assert_eq!(live.note(None, GameField::ShortClipLength), next_use);
        assert_eq!(live.note(None, GameField::Cursor), None, "changed before the game ran");
        assert!(!live.is_held());
        assert_eq!(live.to_write(), &draft, "both are saved at once");
        live.rebase(&draft);
        assert_eq!(live.note(None, GameField::RateControl), None, "the user came back");
    }

    #[test]
    fn a_default_the_running_game_does_not_follow_has_no_note() {
        let mut draft = Settings::default();
        draft.per_game.set(&game(), GameField::Cursor, &Settings::default());
        let mut live = running(&draft);
        draft.recording.cursor = !draft.recording.cursor;
        assert!(live.changed(&draft));
        assert_eq!(live.note(None, GameField::Cursor), None);
        let other = GameId::new("cs2");
        let mut sheet = draft.for_game(&other);
        sheet.recording.frame_rate = 240;
        draft.per_game.set(&other, GameField::FrameRate, &sheet);
        assert!(live.changed(&draft), "another game's own value is saved at once");
        assert!(!live.is_held(), "and restarts nothing");
        assert_eq!(live.note(None, GameField::FrameRate), None);
    }

    #[test]
    fn a_restart_waits_for_apply_and_undo_takes_it_back() {
        let start = Settings::default();
        let mut draft = start.clone();
        let mut live = running(&draft);
        draft.recording.frame_rate = 120;
        assert!(!live.changed(&draft), "nothing new to save");
        assert!(live.is_held());
        assert_eq!(live.held_games(), [(game(), Hold::Restarts)]);
        let restart = Some(Note::Class(ChangeClass::Restart));
        assert_eq!(live.note(None, GameField::FrameRate), restart);
        assert_eq!(live.to_write().recording.frame_rate, start.recording.frame_rate);
        // A live change during the hold waits with it; another section is saved at once.
        draft.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(5));
        draft.general.clip_sound = !draft.general.clip_sound;
        assert!(live.changed(&draft));
        assert_eq!(live.note(None, GameField::RateControl), Some(Note::Waits));
        assert_eq!(live.to_write().recording, start.recording);
        assert_eq!(live.to_write().general.clip_sound, draft.general.clip_sound);
        let undone = live.undone();
        assert_eq!(undone.recording, start.recording, "Undo shows the saved values again");
        live.apply(&draft);
        assert!(!live.is_held());
        assert_eq!(live.to_write(), &draft, "Apply saves everything");
        assert_eq!(live.note(None, GameField::FrameRate), None, "applied");
    }

    #[test]
    fn a_held_own_value_of_the_running_game_stays_out_of_the_file() {
        let mut draft = Settings::default();
        let mut live = running(&draft);
        let mut sheet = draft.for_game(&game());
        sheet.audio.microphone = !sheet.audio.microphone;
        draft.per_game.set(&game(), GameField::Microphone, &sheet);
        live.changed(&draft);
        assert!(live.is_held());
        assert!(!live.to_write().per_game.contains(&game()), "the entry waits too");
        draft.per_game.remove(&game());
        assert!(!live.changed(&draft), "taken back by hand: nothing to save");
        assert!(!live.is_held(), "and nothing waits");
        assert_eq!(live.note(None, GameField::Microphone), None);
    }

    #[test]
    fn a_game_that_stops_ends_the_hold() {
        let mut draft = Settings::default();
        let mut live = running(&draft);
        draft.general.gpu = Some(7.into());
        live.changed(&draft);
        assert!(live.is_held());
        assert_eq!(live.gpu_note(), Some(Note::Class(ChangeClass::Restart)));
        assert_eq!(live.set_running(Vec::new(), &draft), Some(true), "what waited is saved");
        assert!(!live.is_held());
        assert_eq!(live.to_write(), &draft, "nothing is left to restart");
        assert_eq!(live.set_running(Vec::new(), &draft), None, "the same status again");
    }

    /// Regression: a parked game that follows a changed default lost its buffer on the save, since
    /// only the holder was followed.
    #[test]
    fn a_restart_of_a_parked_game_waits_like_the_holders() {
        let mut draft = Settings::default();
        let mut live = Live::new(&draft);
        let runs = [run(game(), true, false), run(kovaaks(), true, true)];
        assert_eq!(live.set_running(live_games(Some(&game()), &runs), &draft), Some(false));
        // A default both follow: both restart, held.
        draft.recording.frame_rate = 120;
        assert!(!live.changed(&draft), "nothing new to save");
        assert_eq!(
            (live.hold(), live.held_games()),
            (Some(Hold::Restarts), &[(game(), Hold::Restarts), (kovaaks(), Hold::Restarts)][..])
        );
        let restart = Some(Note::Class(ChangeClass::Restart));
        assert_eq!(live.note(Some(&kovaaks()), GameField::FrameRate), restart);
        live.apply(&draft);
        assert_eq!(live.to_write(), &draft, "Apply saves it");
        // The parked game's own value: held for it alone, the holder's page has no note.
        let mut sheet = draft.for_game(&kovaaks());
        sheet.audio.microphone = !sheet.audio.microphone;
        draft.per_game.set(&kovaaks(), GameField::Microphone, &sheet);
        assert!(!live.changed(&draft), "nothing new to save");
        assert_eq!(live.held_games(), [(kovaaks(), Hold::Restarts)]);
        assert!(!live.to_write().per_game.contains(&kovaaks()), "its entry waits");
        assert_eq!(live.note(Some(&kovaaks()), GameField::Microphone), restart);
        assert_eq!(live.note(Some(&game()), GameField::Microphone), None);
        assert_eq!(live.note(None, GameField::Microphone), restart, "the default page warns");
        // A raise of the parked game's own bitrate may restart it.
        let mut raised = draft.for_game(&kovaaks());
        raised.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(400));
        draft.per_game.set(&kovaaks(), GameField::RateControl, &raised);
        live.changed(&draft);
        assert_eq!(live.hold(), Some(Hold::Restarts), "the restart beside it decides");
        assert_eq!(live.note(Some(&kovaaks()), GameField::RateControl), Some(Note::MayRestart));
        // The parked game stops: its part of the hold ends, and the file gets what waited.
        let only_holder = [run(game(), true, false)];
        assert_eq!(live.set_running(live_games(Some(&game()), &only_holder), &draft), Some(true));
        assert!(!live.is_held(), "nothing is left to restart");
        assert_eq!(live.to_write(), &draft);
    }

    /// Two games run at once (`a_restart_of_a_parked_game_waits_like_the_holders`).
    fn both(live: &mut Live, draft: &Settings) {
        let runs = [run(game(), true, false), run(kovaaks(), true, true)];
        assert_eq!(live.set_running(live_games(Some(&game()), &runs), draft), Some(false));
    }

    /// A game that stopped ended its part of the hold, but its held own value was only saved
    /// when the whole hold ended.
    #[test]
    fn a_game_that_stops_saves_what_waited_only_for_it() {
        let mut draft = Settings::default();
        let mut own = draft.for_game(&kovaaks());
        own.recording.frame_rate = 60;
        draft.per_game.set(&kovaaks(), GameField::FrameRate, &own);
        let mut live = Live::new(&draft);
        both(&mut live, &draft);
        // A default only the holder follows, and the parked game's own value.
        draft.recording.frame_rate = 120;
        let mut sheet = draft.for_game(&kovaaks());
        sheet.audio.microphone = !sheet.audio.microphone;
        draft.per_game.set(&kovaaks(), GameField::Microphone, &sheet);
        assert!(!live.changed(&draft), "nothing new to save");
        let held = [(game(), Hold::Restarts), (kovaaks(), Hold::Restarts)];
        assert_eq!(live.held_games(), held);
        let only_holder = [run(game(), true, false)];
        let saves = live.set_running(live_games(Some(&game()), &only_holder), &draft);
        assert_eq!(saves, Some(true), "the stopped game's own value is saved");
        assert_eq!(live.to_write().per_game.get(&kovaaks()), draft.per_game.get(&kovaaks()));
        assert_eq!(live.held_games(), [(game(), Hold::Restarts)], "the holder's part waits");
        assert_eq!(live.to_write().recording, Settings::default().recording);
    }

    #[test]
    fn each_held_game_keeps_what_apply_does_to_it() {
        let mut draft = Settings::default();
        let mut live = Live::new(&draft);
        both(&mut live, &draft);
        let mut sheet = draft.for_game(&game());
        sheet.recording.frame_rate = 120;
        draft.per_game.set(&game(), GameField::FrameRate, &sheet);
        let mut raised = draft.for_game(&kovaaks());
        raised.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(400));
        draft.per_game.set(&kovaaks(), GameField::RateControl, &raised);
        live.changed(&draft);
        let held = [(game(), Hold::Restarts), (kovaaks(), Hold::MayRestart)];
        assert_eq!(live.held_games(), held, "a raise beside a sure restart may only restart");
        assert_eq!(live.hold(), Some(Hold::Restarts));
    }

    #[test]
    fn a_new_holder_among_the_same_games_keeps_the_notes() {
        let mut draft = Settings::default();
        let mut live = Live::new(&draft);
        both(&mut live, &draft);
        draft.recording.short_clip_length = TimeSpan::from_secs(10);
        assert!(live.changed(&draft));
        let next_use = Some(Note::Class(ChangeClass::NextUse));
        assert_eq!(live.note(None, GameField::ShortClipLength), next_use);
        let swapped = [run(game(), true, true), run(kovaaks(), true, false)];
        let status = live.set_running(live_games(Some(&kovaaks()), &swapped), &draft);
        assert_eq!(status, Some(false), "the capture moved, nothing to save");
        assert_eq!(live.running(), Some(&kovaaks()));
        assert_eq!(live.note(None, GameField::ShortClipLength), next_use, "the note stays");
        let only = [run(kovaaks(), true, false)];
        live.set_running(live_games(Some(&kovaaks()), &only), &draft);
        assert_eq!(live.note(None, GameField::ShortClipLength), None, "a game left");
    }

    /// Regression: a preset counted with the 2160p its budget plans, so 30 Mbit/s over the 13 it ran
    /// at on 1080p was no raise, and the encoder's refusal emptied the replay buffer unasked.
    #[test]
    fn a_bitrate_over_what_a_preset_may_run_at_waits() {
        let start = Settings::default();
        let mut draft = start.clone();
        let mut live = running(&draft);
        draft.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(30));
        assert!(Bitrate::from_mbps(30) < start.recording.planned_bitrate());
        live.changed(&draft);
        assert_eq!(live.hold(), Some(Hold::MayRestart));
        // A small game under a taller chosen height is not scaled up to it.
        let mut tall = start;
        tall.recording.resolution = OutputResolution::Height(1440);
        let mut own = tall.clone();
        own.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(20));
        assert!(raises_bitrate(&tall, &own), "Balanced's own rate at 1440p");
        draft.recording.rate_control = RateControl::Preset(RatePreset::High);
        live.changed(&draft);
        assert_eq!(live.hold(), Some(Hold::MayRestart), "the higher preset");
        draft.recording.rate_control = RateControl::Preset(RatePreset::Small);
        live.changed(&draft);
        assert_eq!(live.hold(), None);
    }

    #[test]
    fn a_higher_bitrate_of_the_running_game_waits_and_a_lower_one_applies_now() {
        let start = Settings::default();
        let mut draft = start.clone();
        let mut live = running(&draft);
        draft.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(150));
        assert!(!live.changed(&draft), "nothing new to save");
        assert_eq!(live.hold(), Some(Hold::MayRestart));
        assert_eq!(live.note(None, GameField::RateControl), Some(Note::MayRestart));
        assert_eq!(live.to_write().recording, start.recording, "the file keeps the old rate");
        // A live change beside it waits with it; a restart beside it makes the hold a sure one.
        draft.recording.cursor = !draft.recording.cursor;
        live.changed(&draft);
        assert_eq!(live.note(None, GameField::Cursor), Some(Note::Waits));
        draft.recording.frame_rate = 120;
        live.changed(&draft);
        assert_eq!(live.hold(), Some(Hold::Restarts));
        assert_eq!(live.note(None, GameField::RateControl), Some(Note::MayRestart));
        // Back under the rate in force: saved at once.
        draft = start.clone();
        draft.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(5));
        assert!(live.changed(&draft));
        assert_eq!(live.hold(), None);
        let live_note = Some(Note::Class(ChangeClass::Live));
        assert_eq!(live.note(None, GameField::RateControl), live_note);
        assert_eq!(live.to_write(), &draft);
        // Apply saves a raise, and the next raise is measured against it.
        draft.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(80));
        live.changed(&draft);
        assert_eq!(live.hold(), Some(Hold::MayRestart));
        live.apply(&draft);
        assert_eq!((live.hold(), live.to_write()), (None, &draft));
        // No game runs: nothing waits.
        let mut idle = Live::new(&start);
        draft.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(200));
        assert!(idle.changed(&draft));
        assert_eq!(idle.hold(), None);
    }
}

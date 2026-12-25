//! What the page takes from the recorder's notices: its status, the lists it names (audio
//! devices, GPUs, seen games, running programs, integrations), a failed command and an added
//! game.

use bsp_i18n::kept;
use bsp_ipc::{Command, Notice};
use bsp_model::game::GameId;

use super::SettingsPage;
use crate::activity::Level;
use crate::logic::fields::Field;
use crate::logic::live;
use crate::ui::game::Tab;

/// A notice from the recorder (the shell forwards every one).
pub(super) fn take(page: &mut SettingsPage, notice: &Notice) {
    page.wire.is_online = true;
    match notice {
        Notice::Status { state, health, running, .. } => {
            for issue in page.messages.set_health(health, &page.draft) {
                page.activity.push(Level::Warning, issue);
            }
            page.set_running(live::live_games(state.game(), running));
        }
        Notice::AudioDevices(devices) => {
            page.devices = Some(devices.clone());
            page.refresh();
        }
        Notice::Gpus(gpus) => {
            page.gpus = Some(gpus.clone());
            page.refresh();
        }
        Notice::DetectedGames(games) => {
            page.detected_games.clone_from(games);
            page.detected_revision += 1;
            page.refresh();
        }
        Notice::CommandFailed { what, reason } => {
            if Command::ReloadSettings.is_named(what)
                && let Some(field) = page.last_field
            {
                page.messages.apply_failed(field, reason);
            }
            if crate::ui::games::add::command().is_named(what) {
                page.view.add.failed(reason.as_str());
            }
            page.activity.push(Level::Error, kept!("activity.command_failed", what, reason));
        }
        Notice::Integrations(list) => {
            for sentence in page.mode_off_news.take(list) {
                page.activity.push(Level::Info, sentence);
            }
            page.integrations = Some(list.clone());
            page.integrations_revision += 1;
            page.refresh();
        }
        Notice::MicLevel(level) => page.mic_level = Some(*level),
        Notice::GameAdded(game) => game_added(page, game),
        Notice::AnalogKeyboards(found) => page.keyboards.set(found),
        Notice::RunningPrograms(programs) => page.view.add.listed(programs),
        Notice::ClipSaved { .. } => {}
    }
}

/// The recorder added the program file the user chose as `game`: it gets its entry, its page opens
/// while the dialog still stands, and the file is remembered for its icon (`crate::ui::art`,
/// Programs). An answer nobody waits for changes nothing.
fn game_added(page: &mut SettingsPage, game: &GameId) {
    let Some((is_open, program)) = page.view.add.answered() else {
        return;
    };
    if let Some(program) = program {
        page.art.remember_program(game, &program);
    }
    page.draft.per_game.add(game);
    page.save_wanted |= page.change(Field::GameRules);
    if is_open {
        page.view.open_game(game, Tab::Recording);
    }
}

//! Add a game: the dialog the gallery's last tile opens, the app's wide dialog
//! (`ui_widgets::layout::dialog`), as the activity log's.
//!
//! - **Running now**, first: the programs that draw with the GPU right now and show a titled window
//!   (`Command::ListRunningPrograms`, sent when the dialog opens, on Refresh and when the recorder
//!   comes back while it stands; `Notice::RunningPrograms`), the one that drew the most first, each
//!   with what the app knows of its game (`logic::games::running_known`): none is left out, so a
//!   recognized game always shows as recognized, on the gallery or switched off. The first is
//!   almost always the game, so it stands alone in a spotlight: its icon, its window's title, its
//!   folder and its tag, with one button. The others follow small under "Also running", each with
//!   its icon, title, file name and a quiet button, and scroll in the list's room while the
//!   spotlight stays ([`spotlight`]). Add (a new program, or a recognized game the gallery does not
//!   list) and Record (a game the user switched off) send the program's path as a chosen file does
//!   (below; the recorder records a switched-off game again when its program is added), and the
//!   line of the program whose file waits says so. Open (a game the gallery lists) opens its page
//!   at Recording. While the recorder measures (about a second) the card says it looks; with none
//!   it says to start the game and Refresh.
//! - **Seen games**: the games the recorder has seen (`Notice::DetectedGames`, `games.json`
//!   until it lists them) that are not on the gallery, the one seen last first, each with where it
//!   was found and Add. Add gives the game its entry (`PerGameSettings::add`) and opens its page
//!   at Recording. The game that runs is never in this list: it is on the gallery already.
//! - **A program file**, last, the way in when the game is not running: "Choose a program
//!   file…" opens the shell's picker for one `.exe`
//!   (`Setup::pick_exe`); the file goes to the recorder (`Command::AddGame`), which alone knows
//!   which game a program is. `Notice::GameAdded` gives that game its entry and opens its page;
//!   `Notice::CommandFailed` shows the recorder's reason under the card the program came from,
//!   in its words. While the recorder has not answered, every Add of a program and the button
//!   wait. A running program's Add takes exactly this way, its icon included.
//! - **Without a recorder** the Running now card says so once for the dialog and offers to start
//!   it (`Action::StartRecorder`); the program button waits for it, and the seen games can still
//!   be added, since an entry is only a setting.
//!
//! Close, Escape and a click on the veil close the dialog; Close has the focus when it opens.

mod spotlight;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use bsp_i18n::{Kept, Text, kept, t, text};
use bsp_ipc::{Command, RunningProgram};
use bsp_model::game::GameId;
use egui::{Context, Id, ScrollArea, Ui};
use ui_base::platform::PickedExe;
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::dialog;

use crate::logic::fields::{Field, FieldMessage, Fix};
use crate::logic::games::{Known, offered, running_known};
use crate::page::{Action, SettingsPage};
use crate::save::When;
use crate::ui::about::activity::Dialog;
use crate::ui::card::{self, Card, Words};
use crate::ui::controls;
use crate::ui::game::Tab;

/// The most rows each list shows before it scrolls, and the fewest in a low window (our own
/// numbers).
const LIST_ROWS: (f32, f32) = (2.0, 5.0);
/// What the dialog takes of the window's height besides its two lists (our own number: its
/// words, the Running now row, the spotlight with "Also running", the program row with a message
/// of two lines, Close and the frame).
const BESIDE_LISTS: f32 = 560.0;
pub(crate) const TITLE: Text = text!("row.add_game");
const SAYS: Text = text!("add.says");
/// The Close button's name for screen readers, apart from the window's own Close.
pub(crate) const CLOSE: Text = text!("add.close");
pub(crate) const CHOOSE: Text = text!("add.choose");
const RUNNING: Text = text!("list.running");
pub(crate) const REFRESH: Text = text!("button.refresh");
const REFRESH_NAME: Text = text!("add.refresh");
pub(crate) const LOOKING: Text = text!("add.looking");
pub(crate) const NONE_RUNNING: Text = text!("add.none_running");
const NONE_RUNNING_HINT: Text = text!("add.none_running_hint");
const NONE_SEEN: Text = text!("add.none_seen");
const NONE_SEEN_HINT: Text = text!("add.none_seen_hint");
const ANOTHER: Text = text!("add.another");
const ANOTHER_HINT: Text = text!("add.another_hint");
const WAITING: Text = text!("add.waiting");
pub(crate) const OFFLINE: Text = text!("add.offline");
pub(crate) const START: Text = text!("add.start");
/// Why a program file never reached the recorder.
pub(crate) const NOT_SENT: Text = text!("add.not_sent");
const UNANSWERED: Text = text!("add.unanswered");

/// What the user chose in the Running now card.
enum Chosen {
    /// Add or Record: the program file goes to the recorder.
    Program(PathBuf),
    /// Open: the game's page.
    Open(GameId),
}

/// `Command::AddGame`'s label, which names the command in a `Notice::CommandFailed`.
pub(crate) fn command() -> &'static str {
    Command::AddGame { path: PathBuf::new() }.label()
}

/// The dialog's state (module doc).
#[derive(Default)]
pub(crate) struct AddGame {
    dialog: Dialog,
    /// Where the program picker's answer arrives while it stands open.
    picking: Option<Receiver<PickedExe>>,
    /// A program file went to the recorder and no answer came yet.
    is_waiting: bool,
    /// The program file that went to the recorder, until its game comes back: its icon is the
    /// game's picture when it has no other (`crate::ui::art`, Programs).
    program: Option<PathBuf>,
    /// Why the last program file was not added.
    failure: Option<Kept>,
    /// The programs that draw with the GPU, as the recorder last listed them; `None` while it
    /// measures.
    running: Option<Vec<RunningProgram>>,
    /// The program file that waits or failed came from the Running now list.
    is_from_running: bool,
}

impl AddGame {
    fn open(&mut self) {
        self.dialog = Dialog::Opening;
        self.failure = None;
        self.running = None;
    }

    /// The recorder listed the programs that draw with the GPU now.
    pub(crate) fn listed(&mut self, programs: &[RunningProgram]) {
        self.running = Some(programs.to_vec());
    }

    /// The recorder came back while the dialog stands: `Command::ListRunningPrograms` to send.
    pub(crate) fn look_again(&mut self) -> Option<Command> {
        self.is_open().then(|| {
            self.running = None;
            Command::ListRunningPrograms
        })
    }

    pub(crate) fn close(&mut self) {
        self.dialog = Dialog::Closed;
    }

    pub(crate) fn is_open(&self) -> bool {
        self.dialog != Dialog::Closed
    }

    /// The program file was not added for `reason`, while one waits for its answer.
    pub(crate) fn failed(&mut self, reason: impl Into<Kept>) {
        self.program = None;
        if std::mem::take(&mut self.is_waiting) {
            self.failure = Some(reason.into());
        }
    }

    /// The link dropped: a file that waits gets no answer.
    pub(crate) fn unanswered(&mut self) {
        self.failed(UNANSWERED);
    }

    /// The recorder answered the program file with its game. `None` when no file waits; else
    /// whether the dialog still stands, so the game's page opens, and the program file.
    pub(crate) fn answered(&mut self) -> Option<(bool, Option<PathBuf>)> {
        let program = self.program.take();
        std::mem::take(&mut self.is_waiting).then(|| (self.is_open(), program))
    }
}

/// Opens the dialog and asks the recorder for the games it has seen and the programs that run.
pub(crate) fn open(page: &mut SettingsPage, ctx: &Context) {
    page.view.add.open();
    page.send_later(ctx, Command::ListDetectedGames);
    page.send_later(ctx, Command::ListRunningPrograms);
}

/// The program file at `path` goes to the recorder (module doc, A program file).
fn send_program(page: &mut SettingsPage, ctx: &Context, path: PathBuf, is_from_running: bool) {
    let add = &mut page.view.add;
    add.failure = None;
    add.is_waiting = true;
    add.is_from_running = is_from_running;
    add.program = Some(path.clone());
    page.send_later(ctx, Command::AddGame { path });
}

/// Takes the program picker's answer once it is there: a chosen file goes to the recorder.
pub(crate) fn take_picked(page: &mut SettingsPage, ctx: &Context) {
    let Some(picking) = &page.view.add.picking else {
        return;
    };
    let answer = match picking.try_recv() {
        Ok(answer) => answer,
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => PickedExe::Failed(t!("picker.stopped").to_owned()),
    };
    let add = &mut page.view.add;
    add.picking = None;
    match answer {
        PickedExe::Chosen(path) => send_program(page, ctx, path, false),
        PickedExe::Cancelled => {}
        PickedExe::Failed(why) => {
            add.is_from_running = false;
            add.failure = Some(kept!("add.no_picker", why));
        }
    }
}

/// Draws the dialog while it stands open (module doc).
pub(crate) fn show(ui: &Ui, page: &mut SettingsPage, now: f64) {
    if !page.view.add.is_open() {
        return;
    }
    let is_new = page.view.add.dialog == Dialog::Opening;
    let id = Id::unique("ui-settings add a game");
    let modal = dialog::show(ui.ctx(), id, dialog::WIDE, |ui| {
        dialog::title(ui, TITLE.get());
        dialog::text(ui, SAYS.get());
        dialog::gap(ui);
        let room = list_room(ui);
        let picked = card::card(ui, None, |ui, card| running(ui, page, card, room));
        dialog::gap(ui);
        let added = card::card(ui, None, |ui, card| seen(ui, page, card, room));
        dialog::gap(ui);
        card::card(ui, None, |ui, card| program(ui, page, card));
        let close = dialog::foot(ui, |ui| {
            let close = Button::secondary(t!("button.close")).named(CLOSE.get()).show(ui);
            if is_new {
                close.request_focus();
            }
            close.clicked()
        });
        (picked, added, close)
    });
    let is_dismissed = modal.should_close();
    let (picked, added, close) = modal.inner;
    page.view.add.dialog = if close || is_dismissed { Dialog::Closed } else { Dialog::Open };
    match picked {
        Some(Chosen::Program(path)) => send_program(page, ui.ctx(), path, true),
        Some(Chosen::Open(game)) => page.view.open_game(&game, Tab::Recording),
        None => {}
    }
    if let Some(game) = added {
        page.draft.per_game.add(&game);
        page.commit(Field::GameRules, When::Now, now);
        page.view.open_game(&game, Tab::Recording);
    }
}

/// The height each list may take before it scrolls: the two share what the rest of the dialog
/// leaves of the window's height.
fn list_room(ui: &Ui) -> f32 {
    let room = (ui.ctx().content_rect().height() - BESIDE_LISTS) / 2.0;
    let (fewest, most) = LIST_ROWS;
    room.clamp(fewest * tokens::SETTINGS_ROW, most * tokens::SETTINGS_ROW)
}

/// The game a program file's name belongs to and whether it records: the catalog's, which records,
/// else a game the recorder has seen, with the user's switch.
fn game_of(page: &SettingsPage, file: &str) -> Option<(GameId, bool)> {
    let catalog = bsp_games::catalog();
    let listed = catalog.listed_by_executable(file).map(|game| (game.id.clone(), true));
    let seen = || page.seen_games().iter().find(|game| game.matches_executable(file));
    listed.or_else(|| seen().map(|game| (game.id.clone(), game.record)))
}

/// The Running now card's head row with Refresh, and what stands in the list's way; `None` when
/// a state row or the offline message stands for the list.
fn running_head(ui: &mut Ui, page: &mut SettingsPage, card: &mut Card) -> Option<()> {
    let is_online = page.is_online();
    let can_refresh = is_online && page.view.add.running.is_some();
    let refresh = card.row(ui, Words::new(RUNNING.get(), None), tokens::SETTINGS_ROW, |ui, _| {
        ui.add_enabled_ui(can_refresh, |ui| controls::button(ui, REFRESH.get(), REFRESH_NAME.get()))
            .inner
    });
    if refresh {
        page.view.add.running = None;
        page.send_later(ui.ctx(), Command::ListRunningPrograms);
    }
    if !is_online {
        let message = FieldMessage::warning(OFFLINE.get()).with(START.get(), Fix::StartRecorder);
        if card.message(ui, &message) {
            page.request(Action::StartRecorder);
        }
        return None;
    }
    if page.view.add.running.is_none() {
        card.row(ui, Words::new(LOOKING.get(), None), tokens::SETTINGS_ROW, |_, _| ());
        return None;
    }
    Some(())
}

/// The Running now card (module doc); what the user chose.
fn running(ui: &mut Ui, page: &mut SettingsPage, card: &mut Card, room: f32) -> Option<Chosen> {
    running_head(ui, page, card)?;
    let listed = page.view.add.running.as_deref().unwrap_or_default();
    // Owned, so the icons below can be read into the page's art.
    let is_listed = |game: &GameId| page.texts.tile(game).is_some();
    let programs: Vec<(RunningProgram, Known)> =
        running_known(listed, |file| game_of(page, file), is_listed)
            .into_iter()
            .map(|(program, known)| (program.clone(), known))
            .collect();
    let Some(((first, first_known), others)) = programs.split_first() else {
        let words = Words::new(NONE_RUNNING.get(), Some(NONE_RUNNING_HINT.get()));
        card.row(ui, words, tokens::SETTINGS_ROW, |_, _| ());
        return None;
    };
    let add = &page.view.add;
    let is_busy = add.is_waiting || add.picking.is_some();
    let waits_for = add.program.clone().filter(|_| add.is_waiting);
    let second = |program: &RunningProgram, words: Option<String>| -> String {
        if waits_for.as_ref() == Some(&program.path) {
            WAITING.get().to_owned()
        } else {
            words.unwrap_or_else(|| program.path.display().to_string())
        }
    };
    let ctx = ui.ctx().clone();
    let mut icon = |program: &RunningProgram| page.art.program_icon(&ctx, &program.path);
    let folder = second(first, first.path.parent().map(|folder| folder.display().to_string()));
    let first_icon = icon(first);
    let has_more = !others.is_empty();
    let shown = (folder.as_str(), first_icon.as_ref());
    let pressed = spotlight::spotlight(ui, (first, first_known), shown, is_busy, has_more);
    let mut picked = pressed.then_some((first, first_known));
    if has_more {
        spotlight::also_running(ui);
        let list = ScrollArea::vertical().id_salt("running now");
        list.max_height(room).auto_shrink([false, true]).show(ui, |ui| {
            for (program, known) in others {
                let file = spotlight::known_words(known).map(str::to_owned).or_else(|| {
                    program.path.file_name().map(|file| file.to_string_lossy().into_owned())
                });
                let file = second(program, file);
                let icon = icon(program);
                if spotlight::also(ui, (program, known), (&file, icon.as_ref()), is_busy) {
                    picked = Some((program, known));
                }
            }
        });
    }
    let picked = picked.map(|(program, known)| match known {
        Known::Listed(game) => Chosen::Open(game.clone()),
        Known::New | Known::Recognized(_) | Known::Off(_) => Chosen::Program(program.path.clone()),
    });
    let add = &page.view.add;
    if add.is_from_running
        && let Some(reason) = &add.failure
    {
        card.message(ui, &FieldMessage::error(reason.said()));
    }
    picked
}

/// The seen games that are not on the gallery (module doc); the one the user added.
fn seen(ui: &mut Ui, page: &SettingsPage, card: &mut Card, room: f32) -> Option<GameId> {
    let games = offered(page.seen_games(), |game| page.texts.tile(game).is_some());
    if games.is_empty() {
        card.row(
            ui,
            Words::new(NONE_SEEN.get(), Some(NONE_SEEN_HINT.get())),
            tokens::SETTINGS_ROW,
            |_, _| (),
        );
        return None;
    }
    let mut added = None;
    let list = ScrollArea::vertical().id_salt("seen games");
    list.max_height(room).auto_shrink([false, true]).show(ui, |ui| {
        for game in games {
            let words = Words::new(&game.name, Some(game.found.label()));
            let add = card.row(ui, words, tokens::SETTINGS_ROW, |ui, _| {
                controls::button(ui, t!("button.add"), &t!("button.add_name", name = &game.name))
            });
            if add {
                added = Some(game.id.clone());
            }
        }
    });
    added
}

/// The program file's row with what stands in its way (module doc).
fn program(ui: &mut Ui, page: &mut SettingsPage, card: &mut Card) {
    let add = &page.view.add;
    let is_busy = add.is_waiting || add.picking.is_some();
    let is_online = page.is_online();
    let hint =
        if add.is_waiting && !add.is_from_running { WAITING.get() } else { ANOTHER_HINT.get() };
    let choose =
        card.row(ui, Words::new(ANOTHER.get(), Some(hint)), tokens::SETTINGS_ROW, |ui, _| {
            ui.add_enabled_ui(is_online && !is_busy, |ui| {
                Button::secondary(CHOOSE.get()).show(ui).clicked()
            })
            .inner
        });
    if choose {
        page.view.add.failure = None;
        page.view.add.picking = Some((page.pick_exe)(ui.ctx()));
    }
    // Offline, the Running now card says so for the dialog (module doc).
    let add = &page.view.add;
    if is_online
        && !add.is_from_running
        && let Some(reason) = &add.failure
    {
        card.message(ui, &FieldMessage::error(reason.said()));
    }
}

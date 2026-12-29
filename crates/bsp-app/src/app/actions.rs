//! What the user asked of the shell this frame, carried out after the pages drew: a move through
//! the history (the gear, a sidebar item, "Back to clips" or a gesture), the sidebar's support link
//! and the Games page's "Leave a tip" (the support page in the browser, a toast with Copy link when
//! the shell refuses), a notice's fix, the library's actions (open a clip in the Viewer, or in Trim
//! from its menu; show, copy or drag out a clip's file, open a folder, a settings section, save the
//! wall's tile size, split a recording into clips), the editor's actions and the settings' folder.
//!
//! Every navigation closes the stage (UI-13): Back from the Viewer or Trim returns to the library
//! under it; Forward, the gear, a page's key and a settings section opened from the notice or the
//! library close it on the way. Opening a settings section (the sidebar, the gear, Ctrl+, or a
//! section asked for elsewhere) scrolls its part to the section's heading (`nav`, Settings
//! sections); Back and Forward leave each part where it was.
//!
//! The library's add-on actions: a clip's menu or delete dialog asks the add-ons what they offer
//! (the menu of a selected clip for the selection's sample too); a picked entry runs as an add-on
//! job (an entry for the selection as one job per selected clip; a clip on which that action
//! already runs is left alone, and a job that ends without a sentence, as one does for a clip its
//! add-on had nothing to do for, toasts nothing; the text a job made for the user, a link, goes on
//! the clipboard with its end, and its toast opens it), opens the add-on's sheet over the app
//! (`addons::ui::sheet`) or puts the entry's text on the clipboard, and "also there" of the delete
//! dialog deletes the clip here only once the add-on reports the copy gone (`addons::deletes`). A
//! clip that needs its add-on leads to the Add-ons page; a clip whose video is not here loads
//! nothing ahead.
//!
//! Only these actions of the user toast here (UW-02): a copied file (the library's Copy file and
//! the Viewer's Copy alike put the file itself on the clipboard), a file that could not be copied
//! or dragged out (`drag_out`), an add-on entry's copied text, and an Explorer that would not open,
//! with the path to copy instead. The editor toasts its own (a saved clip, a failed write).

use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};

use bsp_addon::message::Outcome;
use bsp_addon::message::action::{Does, UPLOAD_NOW};
use bsp_i18n::t;
use bsp_model::ids::ClipId;
use ui_editor::EditorAction;
use ui_library::{Action, AddonAsk, SettingsSection};
use ui_settings::Section;
use ui_theme::theme::icons;
use ui_theme::toasts::{ToastAction, Toasts, WaysOut};

use super::App;
use super::addons::link::Note;
use super::addons::ui::places;
use super::addons::{deletes, moving, trim};
use super::drag_out;
use super::exports;
use super::frame::sidebar::{Asked, SUPPORT_URL};
use super::nav::{Move, Page};
use super::notice::{Choice, Fix};

/// A move through the history; the editor closes first.
pub fn navigate(app: &mut App, ctx: &egui::Context, choice: Move) {
    if choice == Move::Back && app.stage.is_open() {
        app.stage.back(ctx);
        return;
    }
    // A game's page and the overlay editor stand in a settings page's place: Back leaves them
    // first, as their ways back do (`ui_settings::SettingsPage::back`).
    if choice == Move::Back
        && let Page::Settings(section) = app.history.current()
        && app.settings.back(section, &app.settings_query)
    {
        return;
    }
    app.stage.close();
    if choice == Move::Open(Page::Addons) {
        app.settings_query.clear();
    }
    app.history.go(choice);
    if let Page::Settings(section) = app.history.current() {
        app.section = section;
        if let Move::Open(_) = choice {
            app.settings.arrive(section);
        }
    }
}

/// What the frame asked (`frame::sidebar::Asked`): a move, or the support link's page, which
/// opens as About's link does.
pub fn on_frame(app: &mut App, ctx: &egui::Context, asked: Asked) {
    match asked {
        Asked::Go(choice) => navigate(app, ctx, choice),
        Asked::OpenLink(address) => open_link(&mut app.toasts, ctx, address),
    }
}

/// Settings at the page that holds `section`, scrolled to its group, from another page.
pub(super) fn open_settings(app: &mut App, section: Section) {
    app.stage.close();
    app.section = app.settings.open(section);
    app.history.open(Page::Settings(app.section));
}

/// What the settings page asked of the shell (`ui_settings::Action`).
pub fn run_settings_action(app: &mut App, ctx: &egui::Context, action: ui_settings::Action) {
    match action {
        ui_settings::Action::OpenFolder(folder) => open_folder(&mut app.toasts, ctx, &folder),
        ui_settings::Action::ShowFile(file) => {
            reveal(&mut app.toasts, ctx.input(|input| input.time), std::slice::from_ref(&file));
        }
        ui_settings::Action::Open(section) => {
            app.settings_query.clear();
            navigate(app, ctx, Move::Open(Page::Settings(section)));
        }
        ui_settings::Action::StartRecorder => app.link.start_recorder(),
        ui_settings::Action::OpenLink(address) => open_link(&mut app.toasts, ctx, address),
        // The Games page's "Leave a tip" opens what the sidebar's support link opens.
        ui_settings::Action::OpenSupport => on_frame(app, ctx, Asked::OpenLink(SUPPORT_URL)),
        ui_settings::Action::Place(asked) => places::run(app, ctx, asked),
        ui_settings::Action::Move(asked) => moving::view::run(app, ctx, asked),
        ui_settings::Action::Look(at) => {
            app.host.looks.choose(at);
            super::host::dress(app, ctx);
        }
    }
}

/// Opens a web page in the default browser; a toast with Copy link when the shell refuses.
pub(super) fn open_link(toasts: &mut Toasts, ctx: &egui::Context, address: &str) {
    if let Err(error) = ui_base::platform::open_link(address) {
        let now = ctx.input(|input| input.time);
        let ways_out = WaysOut::new(ToastAction::copy(t!("files.copy_link"), address.to_owned()));
        toasts.error(now, t!("files.no_browser", error = error.to_string()), ways_out);
    }
}

/// The way from a toast to the web page `text` was copied for ("Open link"); `None` for text that
/// is no address.
pub(super) fn opens(text: &str) -> Option<ToastAction> {
    let address = text.starts_with("https://").then(|| text.to_owned())?;
    let open = move |_: &egui::Context| ui_base::platform::open_link(&address);
    Some(ToastAction::fallible(icons::ARROW_SQUARE_OUT, t!("files.open_link"), open))
}

pub fn on_notice(app: &mut App, ctx: &egui::Context, choice: Choice) {
    match choice {
        Choice::Hide => app.words.hidden = Some(app.words.problems.clone()),
        Choice::Fix(Fix::Settings(section)) => open_settings(app, section),
        Choice::Fix(Fix::OpenFolder(folder)) => open_folder(&mut app.toasts, ctx, &folder),
        Choice::Fix(Fix::StartRecorder) => app.link.start_recorder(),
        Choice::Fix(Fix::RestartRecorder) => app.link.restart_recorder(),
    }
}

/// Carries out the library page's actions; `window` is the window's `HWND`, the clipboard's
/// owner for Copy file and the source of a file drag.
pub fn run_library_actions(
    app: &mut App,
    (ctx, window): (&egui::Context, Option<NonZeroIsize>),
    actions: Vec<Action>,
) {
    let now = ctx.input(|input| input.time);
    for action in actions {
        match action {
            Action::Open(clip) => app.stage.open(ctx, &app.library, clip),
            Action::Trim(clip) => app.stage.open_trim(ctx, &app.library, clip),
            Action::Split(clip) => super::split::start(app, ctx, clip),
            Action::Prefetch(clip) if app.library.is_here(clip) => {
                app.stage.prefetch(&app.library, clip);
            }
            // A clip loaded ahead for a tile the pointer left, or one that went, lets go.
            Action::LetGo(clip) => app.stage.let_go(clip),
            Action::Delete(clip) => {
                app.stage.let_go(clip);
                app.host.clips_changed(&[clip]);
            }
            Action::RevealInFolder(videos) => reveal(&mut app.toasts, now, &videos),
            Action::CopyFiles(videos) => copy_files(&mut app.toasts, (now, window), &videos),
            Action::DragFiles(videos) => drag_out::run(app, (ctx, window), &videos),
            Action::OpenFolder(folder) => open_folder(&mut app.toasts, ctx, &folder),
            Action::OpenLink(address) => open_link(&mut app.toasts, ctx, &address),
            Action::OpenSettings(SettingsSection::Hotkeys) => open_settings(app, Section::Hotkeys),
            Action::OpenSettings(SettingsSection::ClipFolder) => {
                open_settings(app, Section::Storage);
            }
            Action::OpenSettings(SettingsSection::Addons) => {
                navigate(app, ctx, Move::Open(Page::Addons));
            }
            Action::AskOffers(clips) => {
                let first = clips.first().and_then(|&clip| app.library.entry(clip));
                let video = first.map(|entry| entry.video_path.to_string_lossy().into_owned());
                let clips: Vec<String> = clips.iter().map(ToString::to_string).collect();
                app.addons.ask_offers(&clips, video.as_deref());
            }
            Action::Addon(ask) => run_addon(app, ctx, ask),
            // The wall's Ctrl+wheel: saved as General > Library > Tile size.
            Action::TileSize(size) => app.settings.set_tile_size(size, now),
            Action::Export { clips, preset } => {
                exports::entries::from_library(app, &clips, &preset);
            }
            Action::EditPresets => edit_presets(app, ctx),
            Action::Recode { clips, template } => super::recodes::ask(app, ctx, &clips, template),
            // The next open compares the editor's clip with the library's and reloads it; a
            // clip whose video is not here loads nothing ahead.
            Action::Favourite(clip, _) | Action::Rename(clip, _) => app.host.clips_changed(&[clip]),
            Action::Prefetch(_) => {}
        }
    }
}

/// Carries out an add-on's entry the user picked (module doc): the host's own Stop ends the app's
/// job on the clip; an entry that opens a sheet opens it over the app; one that copies text copies
/// it; any other runs as a job, unless the same action of that add-on already runs on the clip (a
/// selection picked twice). A refused start toasts why.
fn run_addon(app: &mut App, ctx: &egui::Context, ask: AddonAsk) {
    let now = ctx.input(|input| input.time);
    let clip = ask.clip.to_string();
    if ask.action == super::addons::ui::STOP {
        app.addons_kept.stopped.extend(app.addons.stop_job(&clip));
        return;
    }
    if ask.then_delete {
        return deletes::add(app, ctx, ask);
    }
    let does = app.addons.offer(&ask.addon, &clip, &ask.action).map(|offer| offer.does);
    let runs = app.addons.job_on(&clip);
    let runs = runs.is_some_and(|(addon, _, action)| addon == ask.addon && action == ask.action);
    let started = match does {
        Some(Does::OpensSheet { view }) => {
            let sheet = &mut app.addons_kept.sheet;
            super::addons::ui::sheet::open(
                ctx,
                &mut app.addons,
                sheet,
                (&ask.addon, &view, ask.clip),
            )
        }
        Some(Does::CopiesText { text, sentence }) => {
            let open = opens(&text);
            ctx.copy_text(text);
            let said = sentence.unwrap_or_else(|| t!("files.copied_text").to_owned());
            app.toasts.success(now, said, open);
            Ok(())
        }
        _ if runs => Ok(()),
        _ => app.addons.start(&ask.addon, &ask.action, Some(clip), ask.choice).map(|_job| ()),
    };
    if let Err(sentence) = started {
        let sentence = sentence.said();
        let ways = WaysOut::new(ToastAction::copy(t!("copy_message"), sentence.clone()));
        app.toasts.error(now, sentence, ways);
    }
}

/// The Viewer's "Try again" on the open clip's failed upload: the add-on that failed it uploads
/// it again, as the card's "Try again" asks.
fn try_upload_again(app: &mut App, ctx: &egui::Context, id: ClipId) {
    let Some(on) = app.addons.live(&id.to_string()) else { return };
    let ask = AddonAsk {
        clip: id,
        addon: on.addon,
        action: UPLOAD_NOW.to_owned(),
        choice: None,
        then_delete: false,
    };
    run_addon(app, ctx, ask);
}

/// What the Add-ons page asked: an add-on's page, an add-on started again, or the question before
/// one is uninstalled.
pub fn on_addons_page(app: &mut App, ctx: &egui::Context, asked: super::addons::ui::list::Asked) {
    use super::addons::ui::list::Asked;
    match asked {
        Asked::Open(at) => navigate(app, ctx, Move::Open(Page::Addon(at))),
        Asked::Restart(id) => app.addons.restart(&id),
        Asked::Uninstall(at) => super::addons::ui::uninstall::ask(app, at),
    }
}

/// What an add-on's link noted (`addons`): a job's end with its toast, a clip the add-on
/// changed on the disk, which the library reads again, or a sheet that closed itself. The end of a copy's delete the delete
/// dialog asked for deletes the clip here too, and only a delete that went well.
pub fn on_addon(app: &mut App, ctx: &egui::Context, note: Note) {
    let now = ctx.input(|input| input.time);
    // Of a delete of several clips one toast says how many went (`ui_library`), not one a copy.
    let is_one_of_many = deletes::on_note(app, ctx, &note);
    // A job the user stopped ends as asked; its sentence is no error (`addons::ui::STOP`).
    let mut stopped = false;
    if let Note::Finished { job, .. } = &note {
        stopped = app.addons_kept.stopped.contains(job);
        app.addons_kept.stopped.retain(|kept| kept != job);
    }
    // A step of a trim of a clip on its copy, of a re-encode or of a move: they say what came of
    // it.
    if trim::on_note(app, ctx, &note, stopped)
        || super::recodes::on_note(app, ctx, &note)
        || moving::on_note(app, ctx, &note)
    {
        return;
    }
    match note {
        Note::Finished { clip, result: Ok((outcome, sentence)), copies, .. } => {
            let open = copies.as_deref().and_then(opens);
            if let Some(text) = copies {
                ctx.copy_text(text);
            }
            let id = clip.as_deref().and_then(|clip| clip.parse::<ClipId>().ok());
            match (outcome, id) {
                (Outcome::Deleted, Some(id)) => {
                    app.stage.deleted(ctx, &app.library, id);
                    app.library.remove(id);
                }
                (Outcome::Changed | Outcome::ChangedInPart, id) => {
                    // The video may have left this PC: the stage lets go of it first.
                    if let Some(id) = id {
                        app.stage.let_go(id);
                    }
                    app.library.refresh(&app.background);
                }
                _ => {}
            }
            match sentence {
                // Not all of what the user asked for was done: the sentence says what stayed.
                Some(sentence) if outcome == Outcome::ChangedInPart => {
                    app.toasts.warning(now, sentence, None);
                }
                Some(sentence) if !is_one_of_many => app.toasts.success(now, sentence, open),
                _ => {}
            }
        }
        Note::Finished { result: Err(sentence), .. } if stopped => {
            app.library.refresh(&app.background);
            app.toasts.info(now, sentence.said());
        }
        Note::Finished { result: Err(sentence), .. } => {
            // Half done is possible (a remote copy went, the local video stayed): read again.
            app.library.refresh(&app.background);
            let sentence = sentence.said();
            app.toasts.error(
                now,
                sentence.clone(),
                WaysOut::new(ToastAction::copy(t!("copy_message"), sentence)),
            );
        }
        Note::Changed(_) => app.library.refresh(&app.background),
        Note::ViewResult { open, done } => {
            let sheet = &mut app.addons_kept.sheet;
            if super::addons::ui::sheet::closed(ctx, &mut app.addons, sheet, open) {
                tracing::info!(
                    "An add-on's sheet closed ({}).",
                    if done { "done" } else { "cancelled" }
                );
            }
        }
        // `Addons::poll` marks a failed view on the view itself.
        Note::ViewFailed { .. } => {}
    }
}

/// Copy file: the videos on the clipboard as files, then a toast that says so or why not.
pub(super) fn copy_files(
    toasts: &mut Toasts,
    (now, window): (f64, Option<NonZeroIsize>),
    videos: &[PathBuf],
) {
    let paths: Vec<&Path> = videos.iter().map(PathBuf::as_path).collect();
    let copied = window.map_or_else(
        || Err(std::io::Error::other(t!("files.no_handle"))),
        |owner| bsp_store::library::copy_to_clipboard(owner, &paths),
    );
    match copied {
        Ok(()) if paths.len() == 1 => toasts.success(now, t!("files.copied"), None),
        Ok(()) => toasts.success(now, t!("files.copied_all", count = paths.len()), None),
        Err(error) => {
            let text = t!("files.not_copied", error = error.to_string());
            file_failed(toasts, now, text, videos);
        }
    }
}

/// The toast of files Copy file or a drag could not hand over: `text` says why; the first one's
/// path to copy.
pub(super) fn file_failed(toasts: &mut Toasts, now: f64, text: String, videos: &[PathBuf]) {
    let first = videos.first().map(|video| video.display().to_string()).unwrap_or_default();
    toasts.error(now, text, WaysOut::new(ToastAction::copy(t!("files.copy_path"), first)));
}

/// Carries out the editor's actions; `window` is the window's `HWND`, the clipboard's owner for
/// Copy and the source of the picture's file drag.
pub fn run_editor_actions(
    app: &mut App,
    (ctx, window): (&egui::Context, Option<NonZeroIsize>),
    actions: Vec<EditorAction>,
) {
    let now = ctx.input(|input| input.time);
    for action in actions {
        match action {
            EditorAction::Close => app.stage.back(ctx),
            EditorAction::Open(id) => app.stage.step_to(ctx, &app.library, id),
            // Without a scan of the folder: the export joins the library, the changed clip shows
            // as written, the deleted one leaves.
            EditorAction::Saved(entry) | EditorAction::Updated(entry) => {
                app.host.clips_changed(&[entry.id]);
                app.library.put(entry);
            }
            // "Applies to" a game or all games: the settings hold those overlays.
            EditorAction::OverlayDefaults(overlay) => app.settings.set_overlay(*overlay, now),
            EditorAction::Deleted(id) => {
                app.host.clips_changed(&[id]);
                app.stage.deleted(ctx, &app.library, id);
                app.library.remove(id);
            }
            EditorAction::ShowInFolder(video) => {
                reveal(&mut app.toasts, now, std::slice::from_ref(&video));
            }
            EditorAction::OpenFolder(folder) => open_folder(&mut app.toasts, ctx, &folder),
            EditorAction::CopyFile(video) => {
                copy_files(&mut app.toasts, (now, window), std::slice::from_ref(&video));
            }
            EditorAction::DragFile(video) => {
                drag_out::run(app, (ctx, window), std::slice::from_ref(&video));
            }
            EditorAction::TrimCopy { clip, save } => trim::start(app, ctx, clip, save),
            EditorAction::StopCopyTrim(clip) => trim::stop(app, ctx, clip),
            EditorAction::CopyTrimAgain(clip) => trim::again(app, clip),
            EditorAction::TryUploadAgain(id) => try_upload_again(app, ctx, id),
            EditorAction::Membership { clip, edit } => {
                if let Err(why) = app.library.collect_clip(clip, edit) {
                    app.toasts.warning(now, why, None);
                }
            }
            EditorAction::CreateCollection { clip, path } => {
                if let Err(why) = app.library.collect_new(clip, &path) {
                    app.toasts.warning(now, why, None);
                }
            }
            EditorAction::Export { clip, range, preset, gains } => {
                exports::entries::from_editor(app, clip, (range, gains), &preset);
            }
            EditorAction::EditPresets => edit_presets(app, ctx),
        }
    }
}

/// "Edit presets…": Settings, Export.
fn edit_presets(app: &mut App, ctx: &egui::Context) {
    let page = ui_settings::open_export(&mut app.settings, None);
    navigate(app, ctx, Move::Open(Page::Settings(page)));
}

/// Show in folder: one clip's video selected in its folder, or a selection's, which the menu
/// offers only while they lie in one folder, all selected there.
pub(super) fn reveal(toasts: &mut Toasts, now: f64, videos: &[PathBuf]) {
    let shown = match videos {
        [] => return,
        [video] => ui_base::platform::show_in_folder(video).map_err(|error| (video, error)),
        [first, ..] => {
            let folder = first.parent().unwrap_or(first);
            ui_base::platform::show_selected(folder, videos).map_err(|error| (first, error))
        }
    };
    if let Err((video, error)) = shown {
        explorer_failed(toasts, now, video, &error);
    }
}

pub fn open_folder(toasts: &mut Toasts, ctx: &egui::Context, folder: &Path) {
    if let Err(error) = ui_base::platform::open_folder(folder) {
        let now = ctx.input(|input| input.time);
        explorer_failed(toasts, now, folder, &error);
    }
}

fn explorer_failed(toasts: &mut Toasts, now: f64, path: &Path, error: &std::io::Error) {
    let text = t!("files.no_explorer", error = error.to_string());
    let ways_out =
        WaysOut::new(ToastAction::copy(t!("files.copy_path"), path.display().to_string()));
    toasts.error(now, text, ways_out);
}

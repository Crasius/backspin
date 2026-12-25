//! What the export card's buttons do (`super`, The card):
//!
//! - **The X** cancels the running or waiting export, or closes an ended batch's card; the
//!   chevron opens the queue; Cancel all ends the batch.
//! - **Show in folder** opens one Explorer window on the Exports folder with the batch's files
//!   selected; on a failed export that made none, the clip that could not be exported. It is the
//!   user's click, so it opens also while a game runs.
//! - **Copy file** puts the batch's files on the clipboard as files, to paste into a chat.
//! - **Open in Trim** and **Edit preset** lead to the clip in Trim and to the preset in
//!   Settings, Export; **Change folder** to that page's folder; **Open folder** opens the
//!   Exports folder; **Try again** asks for the failed exports again.
//!
//! Only these toast (UW-02): copied files, and an Explorer window or a clip that did not open.

use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};

use bsp_i18n::t;
use egui::Context;
use ui_theme::toasts::{ToastAction, WaysOut};
use ui_widgets::feedback::job_card::Act;

use super::queue::Event;
use super::{feed, words};
use crate::app::App;
use crate::app::actions::{copy_files, navigate, open_folder};
use crate::app::nav::{Move, Page};

/// Carries out `act`, which the user took on the card; `window` is the clipboard's owner.
pub fn carry_out(app: &mut App, (ctx, window): (&Context, Option<NonZeroIsize>), act: Act) {
    match act {
        Act::ToggleQueue => feed(app, Event::Toggle),
        Act::Cancel => feed(app, Event::Cancel),
        Act::CancelAll => feed(app, Event::CancelAll),
        Act::Close => feed(app, Event::Close),
        Act::TryAgain => feed(app, Event::Retry),
        Act::ShowInFolder => show_in_folder(app, ctx),
        Act::CopyFile | Act::CopyFiles => copy(app, ctx, window),
        Act::OpenInTrim => open_in_trim(app, ctx),
        Act::EditPreset => {
            let preset = words::target(&app.exports.queue, act).map(|order| order.preset.clone());
            let page = ui_settings::open_export(&mut app.settings, preset.as_ref());
            navigate(app, ctx, Move::Open(Page::Settings(page)));
        }
        Act::ChangeFolder => {
            let page = ui_settings::open_export(&mut app.settings, None);
            navigate(app, ctx, Move::Open(Page::Settings(page)));
        }
        Act::OpenFolder => {
            let folder = words::target(&app.exports.queue, act).map(|order| order.folder.clone());
            let folder = folder.unwrap_or_else(|| exports_folder(app));
            open_folder(&mut app.toasts, ctx, &folder);
        }
    }
}

/// The Exports folder as the settings name it now.
fn exports_folder(app: &App) -> PathBuf {
    app.settings.settings().export.exports_folder(app.sources.paths.clips_dir())
}

/// The files the batch made.
fn made(app: &App) -> Vec<PathBuf> {
    app.exports.queue.made().map(|made| made.file.clone()).collect()
}

/// One Explorer window on the folder of `files` with them selected: the batch's end, and Show
/// in folder. An Explorer that does not open toasts why, with the folder's path to copy.
pub fn reveal(app: &mut App, files: &[PathBuf]) {
    let Some(folder) = files.first().and_then(|file| file.parent()) else {
        return;
    };
    if let Err(error) = (app.exports.shell.reveal)(folder, files) {
        explorer_failed(app, folder, &error);
    }
}

fn explorer_failed(app: &mut App, path: &Path, error: &std::io::Error) {
    let now = app.exports.ctx.input(|input| input.time);
    let text = t!("files.no_explorer", error = error.to_string());
    let ways_out =
        WaysOut::new(ToastAction::copy(t!("files.copy_path"), path.display().to_string()));
    app.toasts.error(now, text, ways_out);
}

fn show_in_folder(app: &mut App, ctx: &Context) {
    let files = made(app);
    if !files.is_empty() {
        reveal(app, &files);
        return;
    }
    let source = words::target(&app.exports.queue, Act::ShowInFolder).map(|o| o.source.clone());
    let Some(source) = source else {
        let folder = exports_folder(app);
        open_folder(&mut app.toasts, ctx, &folder);
        return;
    };
    if let Err(error) = ui_base::platform::show_in_folder(&source) {
        explorer_failed(app, &source, &error);
    }
}

/// Copy file: the batch's files on the clipboard as files, then a toast that says so or why
/// not.
fn copy(app: &mut App, ctx: &Context, window: Option<NonZeroIsize>) {
    let files = made(app);
    let now = ctx.input(|input| input.time);
    copy_files(&mut app.toasts, (now, window), &files);
}

/// Opens the clip that is too long for its preset in Trim, over the library.
fn open_in_trim(app: &mut App, ctx: &Context) {
    let source = words::target(&app.exports.queue, Act::OpenInTrim).map(|o| o.source.clone());
    let clip = source.and_then(|source| {
        app.library.entries().iter().find(|entry| entry.video_path == source).map(|e| e.id)
    });
    let Some(clip) = clip else {
        let now = ctx.input(|input| input.time);
        app.toasts.warning(now, t!("clip_gone"), None);
        return;
    };
    navigate(app, ctx, Move::Open(Page::Library));
    app.stage.open_trim(ctx, &app.library, clip);
}

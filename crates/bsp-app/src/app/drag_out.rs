//! Clips dragged out of the window as files: the library's tiles carried past the window's edge
//! (`ui_library::Action::DragFiles`) and the Viewer's picture (`EditorAction::DragFile`) end in
//! Windows' file drag of their videos (`bsp_store::library::drag_out`), which a browser's upload
//! page, a chat app or Explorer takes as a drag from Explorer.
//!
//! The drag is modal: Windows runs its own loop on the UI thread until the user drops or cancels,
//! and the window does not redraw meanwhile. That loop takes the button's release, so neither winit
//! nor egui sees it. After the drag the page's drag payload goes at once, and the next pass's raw
//! input gets the release at the pointer's last place and the pointer's leave ([`release`] through
//! [`after`], from `ui_shell::App::raw_input_hook`; the place waits in egui's temporary data): no
//! press, drag or hover stays behind. The files Windows hands to this window when the user drops
//! them back on it (winit's drop target) go there too: a drop on Backspin imports nothing.
//!
//! A drag that cannot start (a missing file, no window) says why in a toast, as Copy file does.

use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};

use bsp_i18n::t;
use egui::{Context, Event, Id, Modifiers, PointerButton, Pos2, RawInput};
use ui_theme::toasts::Toasts;

use super::App;
use super::actions::file_failed;

/// Where egui keeps the pointer's place of a file drag that ended, until the next pass.
const ENDED: &str = "file drag out ended";

/// Drags `videos` out of the window as files, then ends the page's drag (module doc).
pub(super) fn run(
    app: &mut App,
    (ctx, window): (&Context, Option<NonZeroIsize>),
    videos: &[PathBuf],
) {
    let (now, at) = ctx.input(|input| {
        let pointer = &input.pointer;
        (input.time, pointer.latest_pos().or_else(|| pointer.interact_pos()).unwrap_or_default())
    });
    drag(&mut app.toasts, (now, window), videos);
    egui::DragAndDrop::clear_payload(ctx);
    ctx.data_mut(|data| data.insert_temp(Id::unique(ENDED), at));
    ctx.request_repaint();
}

/// The next pass's raw input after a file drag ended: [`release`] at the place [`run`] kept.
pub(super) fn after(ctx: &Context, raw: &mut RawInput) {
    if let Some(at) = ctx.data_mut(|data| data.remove_temp::<Pos2>(Id::unique(ENDED))) {
        release(raw, at);
    }
}

/// Windows' file drag of `videos` from `window`; a toast says why when it cannot start.
fn drag(toasts: &mut Toasts, (now, window): (f64, Option<NonZeroIsize>), videos: &[PathBuf]) {
    let paths: Vec<&Path> = videos.iter().map(PathBuf::as_path).collect();
    let dragged = window.map_or_else(
        || Err(std::io::Error::other(t!("files.no_handle"))),
        |owner| bsp_store::library::drag_out(owner, &paths),
    );
    match dragged {
        Ok(is_taken) => {
            let end = if is_taken { "a program took them" } else { "nothing took them" };
            tracing::info!("{} file(s) dragged out of the window; {end}.", paths.len());
        }
        Err(error) => {
            let text = t!("files.not_dragged", error = error.to_string());
            file_failed(toasts, now, text, videos);
        }
    }
}

/// The next pass's raw input after a file drag (module doc): the primary button let go at `at`
/// and the pointer gone, ahead of what came in since, and no file hovered or dropped on the
/// window.
pub(super) fn release(raw: &mut RawInput, at: Pos2) {
    let up = Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    };
    raw.events.splice(0..0, [up, Event::PointerGone]);
    raw.hovered_files.clear();
    raw.dropped_files.clear();
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use egui::{DroppedFile, HoveredFile, Id, Rect, Sense, pos2, vec2};
    use egui_kittest::Harness;
    use ui_theme::toasts::{Severity, ToastAction};

    use super::*;

    /// The clip Windows would hand to the window when it is dropped back on it.
    #[derive(Debug)]
    struct Dropped(PathBuf);

    impl DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            Err("never read".to_owned())
        }
    }

    /// A tile dragged with a payload, then the modal drag that ate the release: after
    /// [`release`] nothing is pressed, dragged, carried or hovered, and the file dropped back on
    /// the window is gone.
    #[test]
    fn after_the_file_drag_no_press_drag_payload_hover_or_dropped_file_stays() {
        let mut harness = Harness::new_ui(|ui| {
            let tile = Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, 120.0));
            let response = ui.interact(tile, Id::unique("tile"), Sense::click_and_drag());
            if response.drag_started() {
                egui::DragAndDrop::set_payload(ui.ctx(), 7_u32);
            }
        });
        harness.hover_at(pos2(50.0, 50.0));
        harness.drag_at(pos2(50.0, 50.0));
        harness.step();
        harness.hover_at(pos2(150.0, 90.0));
        harness.step();
        assert!(harness.ctx.dragged_id().is_some(), "the tile is dragged");
        assert!(egui::DragAndDrop::has_any_payload(&harness.ctx), "and carries its payload");

        // What `run` does once Windows' loop returned.
        egui::DragAndDrop::clear_payload(&harness.ctx);
        let at = harness.ctx.input(|input| input.pointer.latest_pos()).unwrap();
        let mut raw = RawInput {
            hovered_files: vec![HoveredFile::default()],
            dropped_files: vec![Arc::new(Dropped(PathBuf::from("C:/a.mp4")))],
            ..Default::default()
        };
        release(&mut raw, at);
        assert!(raw.hovered_files.is_empty() && raw.dropped_files.is_empty(), "no import");
        for event in raw.events {
            harness.event(event);
        }
        harness.step();
        let ctx = &harness.ctx;
        assert!(!ctx.input(|input| input.pointer.any_down()), "no button stays down");
        assert!(ctx.dragged_id().is_none(), "no drag stays");
        assert!(!egui::DragAndDrop::has_any_payload(ctx), "no payload stays");
        assert!(ctx.input(|input| input.pointer.hover_pos()).is_none(), "no hover stays");
    }

    /// A clip whose file is gone: an error toast with the path to copy, as Copy file's (the
    /// window handle here is no window; the drag fails before it).
    #[test]
    fn a_missing_file_says_why_as_copy_file_does() {
        let mut toasts = Toasts::default();
        let gone = std::env::temp_dir().join("bsp-app drag, gone 2026").join("a b.mp4");
        drag(&mut toasts, (0.0, NonZeroIsize::new(1)), std::slice::from_ref(&gone));
        let standing: Vec<_> = toasts.standing().collect();
        let [toast] = standing.as_slice() else { panic!("one toast") };
        assert_eq!(toast.severity(), Severity::Error);
        assert!(toast.text().starts_with("The file was not dragged: "), "{}", toast.text());
        let ways: Vec<&str> = toast.actions().iter().map(ToastAction::label).collect();
        assert_eq!(ways, ["Copy path"]);
    }
}

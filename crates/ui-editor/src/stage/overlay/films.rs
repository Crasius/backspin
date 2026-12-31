//! The user's own pictures over the open clip (`bsp_model::clip::overlay::films`), as the stage has them.
//!
//! - **On the card** that draws the window ([`OnCard`]), read once each by a worker (`ui_overlay::stills`) from
//!   beside the clip, or from where the looks of the settings have theirs (`bsp_store::library::films::shelf`).
//! - **A new one** (`ui_overlay::adding`) is kept in the place of the look that asked, and then selected, so its
//!   options open.
//! - **Files that no look of the clip names any more** go when the user leaves the clip ([`tidy`]): until then
//!   something may bring them back. Those of the settings' looks are the settings' to delete.

use std::sync::Arc;

use bsp_i18n::Kept;
use bsp_model::clip::overlay::films::FilmId;
use bsp_store::library::films::film_path;
use egui::{Context, Painter, Rect, vec2};
use image::RgbaImage;
use ui_overlay::adding::Keep;
use ui_overlay::rules::Whose;
use ui_overlay::stills::{Stills, Surface};
use ui_player::Over;

use super::{Overlay, home};
use crate::stage::jobs::Op;
use crate::stage::{Editor, EditorEnv};

/// A picture on the card.
pub(in crate::stage) struct OnCard(Over);

impl Surface for OnCard {
    fn of(_ctx: &Context, picture: &RgbaImage) -> Result<Self, Kept> {
        let over = ui_player::lay_picture(picture.dimensions().into(), picture.as_raw());
        over.map(Self).map_err(|reason| Kept::from(reason.sentence()))
    }

    fn paint(&self, painter: &Painter, rect: Rect, radius: f32) {
        self.0.show(painter, rect, radius);
    }
}

/// The pictures of the open clip.
pub(in crate::stage) type Shown = Stills<OnCard>;

/// Goes on with what is on its way: the pictures the clip shows, and a new one the user picked.
pub(in crate::stage) fn follow(editor: &mut Editor, ctx: &Context) {
    let Some(session) = editor.session.as_mut() else { return };
    let Some(overlay) = session.overlay.as_mut() else { return };
    let EditorEnv { clock, spawner, shelf, files, .. } = &editor.env;
    let (entry, defaults) = (&session.entry, &mut editor.overlay_defaults);
    let sidecar = &entry.sidecar;

    let id = || FilmId::new(&**clock);
    let keep = |whose: &Whose| -> Keep {
        if *whose == Whose::Clip {
            let (files, entry) = (Arc::clone(files), entry.clone());
            Box::new(move |id, png| files.add_film(&entry, id, png))
        } else {
            let shelf = shelf.clone();
            Box::new(move |id, png| shelf.put(id, png))
        }
    };
    if let Some(laid) = overlay.adding.follow(id, keep, |job| spawner.spawn_kept(job)) {
        if laid.look == Whose::Clip {
            overlay.seen.see([laid.id()]);
        }
        let mut aim = Overlay::aim(&mut overlay.own, laid.look, sidecar, defaults);
        let side = |pixels: u32| ui_theme::narrow(f64::from(pixels.max(1)));
        let video = &sidecar.video;
        if let Some(part) = laid.lay(&mut aim, vec2(side(video.width), side(video.height))) {
            overlay.edit.select(part);
        }
    }

    overlay.seen.see(overlay.own.iter().flat_map(|own| own.films.ids()));
    let shows = home(overlay.own.as_ref(), overlay.scope, &sidecar.game, defaults);
    let places = |id| vec![film_path(&entry.video_path, id), shelf.path(id)];
    overlay.shown.follow(ctx, &shows.films, places, |job| spawner.spawn(job));
}

/// Opens Windows' picker for what the user asked for on this frame; the picture goes into the look the inspector
/// aims at.
pub(super) fn ask(editor: &mut Editor, ctx: &Context) {
    let overlay = editor.session.as_mut().and_then(|session| session.overlay.as_mut());
    if let Some(overlay) = overlay
        && let Some(wants) = overlay.wants.take()
    {
        overlay.adding.ask((wants, overlay.scope), (editor.env.pick_picture)(ctx));
    }
}

/// The user leaves the clip: the files beside it that its look had and no longer names go (module doc).
pub(super) fn tidy(editor: &mut Editor) {
    let Some(session) = editor.session.as_mut() else { return };
    let Some(overlay) = session.overlay.as_mut() else { return };
    let gone = overlay.seen.gone(overlay.own.iter().map(|own| &own.films));
    if !gone.is_empty() {
        editor.writes.push(&session.entry, Op::Films(gone), (&editor.env.spawner, &editor.done));
    }
}

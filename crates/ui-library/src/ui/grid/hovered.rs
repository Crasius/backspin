//! The tile the pointer rested on: whether it rested long enough, and the overlay that grows from
//! the tile then (`hover::overlay`) and asks what the tile would.

use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_model::settings::HoverPreview as Mode;
use bsp_model::time::TimeSpan;
use egui::{Pos2, Rect, Ui, pos2};

use super::super::card::{self, answer::answer};
use super::super::hover::overlay;
use super::super::layout::Layout;
use super::super::{Page, View, ViewState, menu, tile};
use super::chosen;
use crate::thumbs::Thumb;

/// The wall's visible part: the scroll area's clip, never past the wall's own sides, so a hover
/// overlay stays off the rail beside it; above and below it may grow over the clip's
/// edge.
pub(super) fn visible_wall(ui: &Ui) -> Rect {
    let (clip, own) = (ui.clip_rect(), ui.max_rect());
    Rect::from_min_max(
        pos2(clip.left().max(own.left()), clip.top()),
        pos2(clip.right().min(own.right()), clip.bottom()),
    )
}

/// Whether the pointer rested long enough on the tile of `clip` at `rect` (or its overlay) for the
/// overlay to grow. A clip only on a copy grows it too: the app's preview streams its cut from the
/// copy (the gate here once kept the overlay shut for cloud clips). Never for one whose copy cannot
/// be reached.
pub(super) fn rests_long(
    page: &Page<'_>,
    view: &View<'_>,
    (clip, mark): (ClipId, &card::Mark),
    (pointer, overlay_pointed, rect): (Option<Pos2>, Option<ClipId>, Rect),
) -> bool {
    let stays = pointer.is_some_and(|at| rect.contains(at)) || overlay_pointed == Some(clip);
    stays
        && mark.plays()
        && page.state.rest.is_long_on(clip)
        && view.library.hover_preview != Mode::Off
}

/// The overlay of the tile the pointer rested on long enough, or none; what the user asks of it is
/// asked of its tile.
pub(super) fn show(
    ui: &Ui,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    (rested, wall): (Option<(usize, Rect, Thumb)>, Rect),
    layout: &Layout,
) {
    let Some((place, rect, thumb)) = rested else {
        page.state.overlay.close();
        return;
    };
    let Some(entry) = page.derived.order().get(place).and_then(|&i| page.model.shown().get(i))
    else {
        page.state.overlay.close();
        return;
    };
    let title = page
        .derived
        .order()
        .get(place)
        .and_then(|&index| page.derived.texts(index))
        .map(|texts| texts.title.clone())
        .unwrap_or_default();
    let mode = view.library.hover_preview;
    let response = overlay::show(
        ui,
        &mut page.state.overlay,
        (entry, &title, thumb),
        (rect, wall),
        (mode, view.preview.as_deref_mut()),
    );
    let clip = entry.id;
    let many = card::answer::many_of(page, clip, card::answer::many(page));
    // The overlay grows only from a clip whose video is here.
    let about = menu::Facts {
        clip,
        is_favourite: entry.sidecar.favourite,
        is_pending: page.model.is_pending(clip),
        is_here: true,
        is_blocked: false,
        is_recording: entry.sidecar.kind == ClipKind::Recording,
        has_input: page.state.input.found == Some(clip) && !entry.sidecar.input_removed,
        is_selected: page.state.selection.contains(clip),
        many,
        copies: view.copies,
        joined: &card::answer::joined_of(page, clip),
        export: card::answer::export_of((view.exports, view.recordings), entry, many),
        added: page.places.map(|places| menu::Added { places, model: page.model }),
    };
    if response.drag_started() {
        card::answer::drag(ui.ctx(), page, clip);
    }
    let has_panel = page.state.details.is_open();
    let (ask, has_opened) =
        tile::on_overlay(ui, &response, &about, (chosen(page, clip), has_panel));
    if has_opened {
        card::answer::opened(ui.ctx(), page, view, clip);
    }
    if let Some(ask) = ask {
        answer(ui.ctx(), page, view, (clip, place), ask, layout);
    }
}

/// The moment the overlay's preview showed last frame, for the walkthroughs.
pub(crate) fn preview_at(page_state: &ViewState) -> Option<(ClipId, Rect, Option<TimeSpan>)> {
    let (rect, at) = page_state.overlay.drawn()?;
    Some((page_state.overlay.clip()?, rect, at))
}

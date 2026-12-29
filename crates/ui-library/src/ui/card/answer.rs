//! What the user asked of a card (`super`), carried out: an action for the app, a change for the
//! page, the details panel, the selection, the delete dialog, or an add-on's entry.
//!
//! A menu that opens asks the add-ons what they offer: for its clip, and with a clip of the
//! multi-selection for every selected clip too ([`selected`]; `crate::ui::menu`, The menu of a
//! selected clip). An entry for the selection then runs for every selected clip that takes it
//! (`crate::ui::menu::takes`).
//!
//! An ask on a clip of a multi-selection of two or more acts on every selected clip where it can
//! (`crate::ui::menu`, The menu of a selected clip): one handler per ask, for which one clip is the
//! selection of one ([`chosen_with`]).

use std::path::{Path, PathBuf};

use backspin_contract::place::Place;
use bsp_model::ids::ClipId;
use bsp_model::settings::{ExportPreset, Taken, Template, clip_facts};
use bsp_store::library::ClipEntry;
use egui::{Context, Id, Pos2, Rect};

use crate::ui::added::menu::Target;
use crate::ui::dialog::{Asking, Confirming};
use crate::ui::grid::{clip_at, reading_order};
use crate::ui::layout::Layout;
use crate::ui::menu::{Export, Many, Recordings, in_menu, takes};
use crate::ui::tile::{self, Ask, Step};
use crate::ui::{Action, AddonAsk, Page, SettingsSection, View};

/// What a tile's frame asked (`out`): the add-ons' entries when its menu opened, and its ask.
/// Notes an open menu for the selection's Escape (`crate::ui::select`).
pub(in crate::ui) fn respond(
    ctx: &Context,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    (clip, place): (ClipId, usize),
    (out, layout): (&tile::Out, &Layout),
) {
    page.state.grid.has_menu |= out.is_menu_open;
    if out.is_dragged {
        drag(ctx, page, clip);
    }
    if out.wants_offers {
        // The clicked clip first, wherever it stands in the selection (`AskOffers`).
        let mut asked = joined_of(page, clip);
        asked.retain(|joined| *joined != clip);
        asked.insert(0, clip);
        view.actions.push(Action::AskOffers(asked));
    }
    if let Some(ask) = out.ask {
        answer(ctx, page, view, (clip, place), ask, layout);
    }
}

/// The selected clips in the wall's order, whose add-ons are asked for a selected clip's menu
/// (module doc): none without a selection.
pub(in crate::ui) fn selected(page: &Page<'_>) -> Vec<ClipId> {
    if page.state.selection.is_empty() {
        return Vec::new();
    }
    page.state.selection.in_order(&page.order()).collect()
}

/// `selected` for the menu of `clip`: nothing joins the menu of a clip outside the selection.
pub(in crate::ui) fn joined<'s>(
    page: &Page<'_>,
    clip: ClipId,
    selected: &'s [ClipId],
) -> &'s [ClipId] {
    if page.state.selection.contains(clip) { selected } else { &[] }
}

/// What the menus of the selected clips know of the selection (`crate::ui::menu::Many`): none
/// for a selection of fewer than two. Read once a frame, not once a tile.
pub(in crate::ui) fn many(page: &Page<'_>) -> Option<Many> {
    if page.state.selection.len() < 2 {
        return None;
    }
    let order = page.order();
    let entries: Vec<&ClipEntry> =
        page.state.selection.in_order(&order).filter_map(|id| page.model.entry(id)).collect();
    let folder = |entry: &ClipEntry| entry.video_path.parent().map(Path::to_path_buf);
    let first = entries.first().and_then(|entry| folder(entry));
    Some(Many {
        count: entries.len(),
        is_all_starred: entries.iter().all(|entry| entry.sidecar.favourite),
        is_any_pending: entries.iter().any(|entry| page.model.is_pending(entry.id)),
        is_all_here: entries.iter().all(|entry| page.model.is_here(entry.id)),
        is_one_folder: entries.iter().all(|entry| folder(entry) == first),
    })
}

/// The frame's [`many`] for the menu of `clip`: only a selected clip's menu acts on the
/// selection.
pub(in crate::ui) fn many_of(page: &Page<'_>, clip: ClipId, many: Option<Many>) -> Option<Many> {
    many.filter(|_| page.state.selection.contains(clip))
}

/// What Export and Re-encode offer on the menu of `entry`, with `many` its [`many_of`]: the
/// selection, or the clip.
pub(in crate::ui) fn export_of<'p>(
    (presets, recordings): (&'p [ExportPreset], Option<Recordings<'p>>),
    entry: &'p ClipEntry,
    many: Option<Many>,
) -> Export<'p> {
    let sidecar = &entry.sidecar;
    let one = || Taken::One(clip_facts(sidecar, sidecar.duration, sidecar.audio.len()));
    let (taken, game) = match many {
        Some(_) => (Taken::Many, None),
        None => (one(), Some((&sidecar.game, sidecar.video.codec))),
    };
    Export { presets, taken, recordings, game }
}

/// [`joined`] where the frame's [`selected`] is not at hand.
pub(in crate::ui) fn joined_of(page: &Page<'_>, clip: ClipId) -> Vec<ClipId> {
    if page.state.selection.contains(clip) { selected(page) } else { Vec::new() }
}

/// Carries out what the user asked of a tile: an action for the app, a change for the page, the
/// panel, the menu or the delete dialog. Each wakes the next frame once, which shows the outcome.
pub(in crate::ui) fn answer(
    ctx: &Context,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    (clip, place): (ClipId, usize),
    ask: Ask,
    layout: &Layout,
) {
    let Some(entry) = page.model.entry(clip) else {
        return;
    };
    match ask {
        Ask::Toggle => page.state.selection.toggle(clip),
        Ask::Range { is_added } => {
            let order = reading_order(page, layout);
            page.state.selection.range(&order, clip, is_added);
        }
        Ask::Extend(step) => {
            let to = neighbour(layout, place, step).and_then(|to| clip_at(page, to));
            if let Some(to) = to {
                let order = reading_order(page, layout);
                page.state.selection.extend(&order, clip, to);
                ctx.memory_mut(|memory| memory.request_focus(tile::tile_id(to)));
            }
        }
        Ask::Open => {
            page.state.opened = Some(clip);
            view.actions.push(Action::Open(clip));
        }
        Ask::Show => page.state.details.show_clip(entry),
        Ask::Details => page.state.details.open_on(entry, crate::ui::details::Focus::None),
        Ask::Rename => page.state.details.open_on(entry, crate::ui::details::Focus::Name),
        Ask::AddTag => {
            let clips = chosen_with(page, clip);
            if clips.len() == 1 {
                page.state.details.open_on(entry, crate::ui::details::Focus::Tag);
            } else {
                let (anchor, tile) = anchor(ctx, clip);
                crate::ui::select::tagging::open(page, clips, anchor, Some(tile));
            }
        }
        Ask::AddToCollection => {
            let clips = chosen_with(page, clip);
            let (anchor, tile) = anchor(ctx, clip);
            crate::ui::collections::open_quick_with(page, clips, anchor, Some(tile));
        }
        Ask::Trim => view.actions.push(Action::Trim(clip)),
        Ask::Split => view.actions.push(Action::Split(clip)),
        Ask::OpenFolder => {
            let folder = entry.video_path.parent().unwrap_or(page.clips_dir);
            view.actions.push(Action::OpenFolder(folder.to_path_buf()));
        }
        Ask::Reveal => view.actions.push(Action::RevealInFolder(videos(page, clip))),
        Ask::CopyFile => view.actions.push(Action::CopyFiles(videos(page, clip))),
        Ask::Export(at) => {
            if let Some(preset) = view.exports.get(at) {
                let clips: Vec<ClipId> = chosen_with(page, clip)
                    .into_iter()
                    .filter(|&id| page.model.is_here(id))
                    .collect();
                view.actions.push(Action::Export { clips, preset: preset.id.clone() });
            }
        }
        Ask::EditPresets => view.actions.push(Action::EditPresets),
        Ask::Recode(at) => {
            if let Some(template) = Template::ALL.get(at) {
                let clips = chosen_with(page, clip);
                view.actions.push(Action::Recode { clips, template: *template });
            }
        }
        Ask::Favourite(is_favourite) => {
            let clips = chosen_with(page, clip);
            crate::ui::select::favourite(page, &clips, is_favourite);
        }
        Ask::Delete => {
            let clips = chosen_with(page, clip);
            page.state.confirming = Some(Confirming::new(clips));
        }
        Ask::Blocked => view.actions.push(Action::OpenSettings(SettingsSection::Addons)),
        Ask::Retry => retry(view, clip),
        Ask::Addon(index, variant) => addon(page, view, clip, (index, variant)),
        Ask::Added(index, sub) => added(page, clip, (index, sub)),
    }
    ctx.request_repaint();
}

/// Where the tile of `clip` stands, for a popover that opens at it, and its id, which gets the
/// focus back when the popover closes.
fn anchor(ctx: &Context, clip: ClipId) -> (Rect, Id) {
    let tile = tile::tile_id(clip);
    (ctx.read_response(tile).map_or(Rect::NOTHING, |response| response.rect), tile)
}

/// The videos of [`chosen_with`]: what Show in folder and Copy file hand over.
fn videos(page: &Page<'_>, clip: ClipId) -> Vec<PathBuf> {
    chosen_with(page, clip)
        .iter()
        .filter_map(|&id| page.model.entry(id).map(|entry| entry.video_path.clone()))
        .collect()
}

/// The selection in the wall's order when it holds `clip`, else `clip` alone: what every ask
/// that can act on many acts on (module doc), and a drag.
pub(in crate::ui) fn chosen_with(page: &Page<'_>, clip: ClipId) -> Vec<ClipId> {
    if page.state.selection.contains(clip) {
        let order = page.order();
        page.state.selection.in_order(&order).collect()
    } else {
        vec![clip]
    }
}

/// A drag of the tile of `clip` started: its clips, or the selection's, go onto the page's
/// drag for the collections rail (`crate::ui::collections`).
pub(in crate::ui) fn drag(ctx: &Context, page: &Page<'_>, clip: ClipId) {
    let clips = chosen_with(page, clip);
    egui::DragAndDrop::set_payload(ctx, crate::ui::collections::Dragged::Clips(clips));
}

/// The add-on entry at `index` of the menu of `clip`: its question first when it asks one;
/// else it runs, as the `variant` picked or as its default one, an entry for the selection for every selected clip that takes it, each on its
/// own (module doc).
fn addon(
    page: &mut Page<'_>,
    view: &mut View<'_>,
    clip: ClipId,
    (index, variant): (usize, Option<usize>),
) {
    let Some(copies) = view.copies else { return };
    let joined = joined_of(page, clip);
    let Some(offer) = in_menu(copies, clip, &joined).into_iter().nth(index) else { return };
    if let Some(confirm) = offer.confirm.clone() {
        page.state.asking = Some(Asking::new(clip, offer, confirm));
        return;
    }
    let chosen = if offer.for_selection && page.state.selection.contains(clip) {
        let order = page.order();
        let selected = page.state.selection.in_order(&order);
        selected.filter(|&id| takes(copies, id, &offer)).collect()
    } else {
        vec![clip]
    };
    let picked = match variant {
        Some(at) => offer.variants.get(at),
        None => offer.variants.iter().find(|variant| variant.is_default),
    };
    let choice = picked.map(|variant| variant.id.clone());
    let asks = chosen.into_iter().map(|id| AddonAsk::of(id, &offer, choice.clone()));
    view.actions.extend(asks.map(Action::Addon));
}

/// The entry at `at` of those add-ons put into the menu of `clip` (`crate::ui::added::menu`), for
/// the clip or the selection it is in.
fn added(page: &Page<'_>, clip: ClipId, at: (usize, Option<usize>)) {
    let Some(places) = page.places else { return };
    let clips = chosen_with(page, clip);
    let target = Target { places, place: Place::ClipMenu, model: page.model, clips: &clips };
    crate::ui::added::menu::pick(&target, at);
}

/// "Try again" on `clip`'s failed upload: its add-on's upload again (`super::UPLOAD_NOW`).
fn retry(view: &mut View<'_>, clip: ClipId) {
    if let Some(live) = view.copies.and_then(|copies| copies.live(clip)) {
        view.actions.push(Action::Addon(AddonAsk {
            clip,
            addon: live.addon,
            action: super::UPLOAD_NOW.to_owned(),
            choice: None,
            then_delete: false,
        }));
    }
}

/// The tile a Shift+arrow from `place` reaches: the one read before or after it, or in the row
/// above or below the one nearest in its column, across the day headings.
fn neighbour(layout: &Layout, place: usize, step: Step) -> Option<usize> {
    let at = layout.tile_rect(place, Pos2::ZERO)?.0.center();
    match step {
        Step::Left => layout.read_beside(place, false),
        Step::Right => layout.read_beside(place, true),
        Step::Up | Step::Down => {
            let is_beyond = |y: f32| if step == Step::Up { y < at.y - 1.0 } else { y > at.y + 1.0 };
            layout
                .places()
                .filter_map(|other| Some((other, layout.tile_rect(other, Pos2::ZERO)?.0)))
                .filter(|(_, rect)| is_beyond(rect.center().y))
                .min_by(|(_, a), (_, b)| {
                    let key = |rect: &Rect| {
                        ((rect.center().y - at.y).abs(), (rect.center().x - at.x).abs())
                    };
                    key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(other, _)| other)
        }
    }
}

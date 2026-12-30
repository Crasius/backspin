//! What the user asked of a card (`super`), carried out: an action for the app, a change for the
//! page, the details panel, the selection, the delete dialog, or an add-on's entry.
//!
//! A menu that is about to open asks the storages what they offer: for its clip, and with a clip of the
//! multi-selection for every selected clip too ([`Picked`]; `crate::ui::menu`, The menu of a
//! selected clip). An entry for the selection then runs for every clip it was offered for that still
//! takes it ([`takes`]).
//!
//! An ask on a clip of a multi-selection of two or more acts on every selected clip where it can
//! (`crate::ui::menu`, The menu of a selected clip): one handler per ask, for which one clip is the
//! selection of one ([`chosen_with`]).

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::iter;
use std::path::PathBuf;
use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::Place;
use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_model::settings::{ExportPreset, Taken, Template, clip_facts};
use bsp_store::library::ClipEntry;
use egui::{Context, Id, PointerButton, Pos2, Rect};
use ui_view::Places;
use ui_view::menu::Whose;
use ui_view::menu::clips::{self, Clips, Target};

use crate::logic::Model;
use crate::logic::selection::Selection;
use crate::ui::added::menu;
use crate::ui::card::rows;
use crate::ui::dialog::Confirming;
use crate::ui::grid::{clip_at, reading_order};
use crate::ui::layout::Layout;
use crate::ui::menu::stored::takes;
use crate::ui::menu::{Added, Export, Facts, Many, Recordings};
use crate::ui::tile::{self, Ask, Step};
use crate::ui::{Action, AddonAsk, Page, SettingsSection, View};

/// What stands for the clip that is asked something of.
#[derive(Clone, Copy)]
pub(in crate::ui) enum Stands<'l> {
    /// Its tile, at this place of the wall.
    Tile(usize, &'l Layout),
    /// What an add-on draws ([`rows`]), as egui knows it, and the view it is in.
    Row { id: Id, view: Id },
}

impl Stands<'_> {
    fn id(self, clip: ClipId) -> Id {
        match self {
            Self::Tile(..) => tile::tile_id(clip),
            Self::Row { id, .. } => id,
        }
    }

    /// The add-on's view it is in.
    fn view(self) -> Option<Id> {
        if let Self::Row { view, .. } = self { Some(view) } else { None }
    }
}

/// What a tile's frame asked (`out`): the add-ons' entries when its menu opened, and its ask.
/// Notes an open menu for the selection's Escape (`crate::ui::select`).
pub(in crate::ui) fn respond(
    ctx: &Context,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    clip: ClipId,
    (out, stands): (&tile::Out, Stands<'_>),
) {
    page.state.grid.has_menu |= out.is_menu_open;
    if out.is_dragged {
        drag(ctx, page, clip);
    }
    // The hover overlay over the tile may be what is pressed.
    let is_pressed = ctx.input(|input| {
        let button = PointerButton::Secondary;
        input.pointer.button_down(button) || input.pointer.button_released(button)
    });
    let id = stands.id(clip);
    if out.may_open || out.is_menu_open {
        opens(page, view, (clip, id));
    } else if page.state.grid.asked == Some(id) && !is_pressed {
        page.state.grid.asked = None;
    }
    if let Some(ask) = &out.ask {
        answer(ctx, page, view, (clip, stands), ask);
    }
}

/// The menu of `clip` is about to open or open, on `id` (its tile or what an add-on draws for it) or
/// on the hover overlay: the add-ons that decide per clip are asked, and the storages, these once.
pub(in crate::ui) fn opens(page: &mut Page<'_>, view: &mut View<'_>, (clip, id): (ClipId, Id)) {
    let picked = picked(page);
    if let Some(places) = page.places {
        clips::ask(&picked.around(places, page.model, clip));
    }
    if view.copies.is_some() && page.state.grid.asked.replace(id) != Some(id) {
        // The clicked clip first, wherever it stands in the selection (`AskOffers`).
        let joined = joined(page, clip, &picked.clips).iter().copied();
        let asked = iter::once(clip).chain(joined.filter(|joined| *joined != clip)).collect();
        view.actions.push(Action::AskOffers(asked));
    }
}

/// The selection as a frame reads it.
pub(in crate::ui) struct Picked {
    /// The selection, the wall and the library it was put together from, by their revisions.
    of: (u64, u64, u64),
    /// The selected clips in the wall's order, whose add-ons are asked for a selected clip's menu
    /// (module doc).
    pub clips: Vec<ClipId>,
    pub said: Many,
    /// They, for whoever asks for one of them.
    set: HashSet<ClipId>,
    /// They, as the add-ons' entries in their menus go by them.
    known: Clips,
    /// The game all of them are of; none where they are of several.
    game: Option<String>,
}

impl Picked {
    /// What the menus of the selected clips know of the selection (`crate::ui::menu::Many`): none
    /// for a selection of fewer than two.
    pub fn many(&self) -> Option<Many> {
        (self.clips.len() >= 2).then_some(self.said)
    }

    pub fn has(&self, clip: ClipId) -> bool {
        self.set.contains(&clip)
    }

    /// What the menu of `clip` is about: the selection it is in, or that clip.
    pub fn around<'a>(&'a self, places: &'a Places, model: &'a Model, clip: ClipId) -> Target<'a> {
        if self.has(clip) {
            let at = Some(menu::known_of(model, &[clip]));
            Target { at, ..self.target(places) }
        } else {
            menu::target_of((places, Place::ClipMenu), model, &[clip], None)
        }
    }

    /// What a view that stands at the bar is about.
    pub fn about(&self) -> About {
        self.known.about()
    }

    pub fn game(&self) -> Option<&str> {
        self.game.as_deref()
    }

    /// The selection as its bar is about it.
    pub fn target<'a>(&'a self, places: &'a Places) -> Target<'a> {
        let (clips, game) = (Cow::Borrowed(&self.known), self.game.as_deref());
        Target { places, place: Place::ClipMenu, clips, at: None, game }
    }
}

/// The selection as this frame reads it, put together again only when a clip was picked, the wall's
/// order changed or a clip did.
pub(in crate::ui) fn picked(page: &mut Page<'_>) -> Rc<Picked> {
    let revisions = (page.derived.arranged(), page.model.version());
    let of = (page.state.selection.revision(), revisions.0, revisions.1);
    let last = page.state.picked.take().filter(|last| last.of == of);
    let own = last.unwrap_or_else(|| Rc::new(put_together(page, of)));
    page.state.picked.insert(own).clone()
}

fn put_together(page: &Page<'_>, of: (u64, u64, u64)) -> Picked {
    let (model, clips) = (page.model, joined_in_order(page));
    let entries: Vec<&ClipEntry> = clips.iter().filter_map(|&id| model.entry(id)).collect();
    let known = menu::known_of(model, &clips);
    let folder = entries.first().and_then(|entry| entry.video_path.parent());
    let said = Many {
        count: entries.len(),
        is_all_starred: !entries.is_empty() && entries.iter().all(|entry| entry.sidecar.favourite),
        is_any_pending: known.is_saving,
        is_all_here: known.is_here,
        is_one_folder: entries.iter().all(|entry| entry.video_path.parent() == folder),
    };
    let game = menu::game_of(entries).map(str::to_owned);
    let set = clips.iter().copied().collect();
    Picked { of, clips, said, set, known, game }
}

/// The selected clips in the wall's order.
fn joined_in_order(page: &Page<'_>) -> Vec<ClipId> {
    if page.state.selection.is_empty() {
        return Vec::new();
    }
    page.state.selection.in_order(page.derived.clips()).collect()
}

/// `selected` for the menu of `clip`: nothing joins the menu of a clip outside the selection.
pub(in crate::ui) fn joined<'s>(
    page: &Page<'_>,
    clip: ClipId,
    selected: &'s [ClipId],
) -> &'s [ClipId] {
    if page.state.selection.contains(clip) { selected } else { &[] }
}

/// The frame's [`Picked::many`] for the menu of `clip`: only a selected clip's menu acts on the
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

/// What the menu and the keys of `entry` go by, which plays from this PC when it `is_here`.
pub(in crate::ui) fn facts<'a>(
    page: &'a Page<'_>,
    view: &'a View<'_>,
    (entry, (is_here, is_blocked)): (&'a ClipEntry, (bool, bool)),
    picked: &'a Picked,
) -> Facts<'a> {
    let clip = entry.id;
    let many = many_of(page, clip, picked.many());
    Facts {
        clip,
        is_favourite: entry.sidecar.favourite,
        is_pending: page.model.is_pending(clip),
        is_here,
        is_blocked,
        is_recording: entry.sidecar.kind == ClipKind::Recording,
        is_selected: page.state.selection.contains(clip),
        many,
        copies: view.copies,
        joined: joined(page, clip, &picked.clips),
        export: export_of((view.exports, view.recordings), entry, many),
        added: page.places.map(|places| Added { places, model: page.model }),
    }
}

/// Carries out what the user asked of a tile: an action for the app, a change for the page, the
/// panel, the menu or the delete dialog. Each wakes the next frame once, which shows the outcome.
pub(in crate::ui) fn answer(
    ctx: &Context,
    page: &mut Page<'_>,
    view: &mut View<'_>,
    (clip, stands): (ClipId, Stands<'_>),
    ask: &Ask,
) {
    let Some(entry) = page.model.entry(clip) else {
        return;
    };
    match ask {
        Ask::Toggle => {
            page.state.selection.toggle(clip);
            page.state.grid.range_from = stands.view();
        }
        Ask::Range { is_added } => {
            let order = order(page, stands, (None, clip));
            range(page, stands, |selection| selection.range(&order, clip, *is_added));
        }
        Ask::Extend(step) => {
            let to = match stands {
                Stands::Tile(place, layout) => {
                    let to = neighbour(layout, place, *step).and_then(|to| clip_at(page, to));
                    to.map(|to| (to, tile::tile_id(to)))
                }
                Stands::Row { id, .. } => {
                    let to = rows::beside(&page.state.grid.rows, id, *step);
                    to.map(|to| (to.clip, to.id))
                }
            };
            if let Some((to, id)) = to {
                let order = order(page, stands, (Some(clip), to));
                range(page, stands, |selection| selection.extend(&order, clip, to));
                ctx.memory_mut(|memory| memory.request_focus(id));
            }
        }
        Ask::Open => {
            page.state.opened = Some(clip);
            view.actions.push(Action::Open(clip));
        }
        Ask::Show => page.state.details.show_clip(entry),
        Ask::Details => page.state.details.open_on(entry, crate::ui::details::Focus::None),
        Ask::Rename => page.state.details.open_on(entry, crate::ui::details::Focus::Name),
        Ask::Trim => view.actions.push(Action::Trim(clip)),
        Ask::Split => view.actions.push(Action::Split(clip)),
        Ask::OpenFolder => {
            let folder = entry.video_path.parent().unwrap_or(page.clips_dir);
            view.actions.push(Action::OpenFolder(folder.to_path_buf()));
        }
        Ask::Reveal => view.actions.push(Action::RevealInFolder(videos(page, clip))),
        Ask::CopyFile => view.actions.push(Action::CopyFiles(videos(page, clip))),
        Ask::Export(at) => {
            if let Some(preset) = view.exports.get(*at) {
                let clips: Vec<ClipId> = chosen_with(page, clip)
                    .into_iter()
                    .filter(|&id| page.model.is_here(id))
                    .collect();
                view.actions.push(Action::Export { clips, preset: preset.id.clone() });
            }
        }
        Ask::EditPresets => view.actions.push(Action::EditPresets),
        Ask::Recode(at) => {
            if let Some(template) = Template::ALL.get(*at) {
                let clips = chosen_with(page, clip);
                view.actions.push(Action::Recode { clips, template: *template });
            }
        }
        Ask::Favourite(is_favourite) => {
            let clips = chosen_with(page, clip);
            crate::ui::select::favourite(page, &clips, *is_favourite);
        }
        Ask::Delete => {
            let clips = chosen_with(page, clip);
            page.state.confirming = Some(Confirming::new(clips, page.model));
        }
        Ask::Blocked => view.actions.push(Action::OpenSettings(SettingsSection::Addons)),
        Ask::Retry => retry(view, clip),
        Ask::Stored(whose) => stored(page, view, whose),
        Ask::Added(choice) => {
            if let Some(places) = page.places {
                let owner = menu::stands_at(ctx, stands.id(clip));
                menu::choose((places, page.model), choice, owner);
            }
        }
    }
    ctx.request_repaint();
}

/// The order a range runs in that ends at `ends.1`: the wall's as it is read, or that of an add-on's
/// view ([`rows::order`]).
fn order(page: &Page<'_>, stands: Stands<'_>, ends: (Option<ClipId>, ClipId)) -> Vec<ClipId> {
    match stands {
        Stands::Tile(_, layout) => reading_order(page, layout),
        Stands::Row { view, .. } => rows::order(page, view, ends),
    }
}

/// Selects a range with `pick`. Where it has a new start, that is where `stands` is.
fn range(page: &mut Page<'_>, stands: Stands<'_>, pick: impl FnOnce(&mut Selection)) {
    let start = page.state.selection.anchor();
    pick(&mut page.state.selection);
    if page.state.selection.anchor() != start {
        page.state.grid.range_from = stands.view();
    }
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
    if page.state.selection.contains(clip) { joined_in_order(page) } else { vec![clip] }
}

/// A drag of the tile of `clip` started: its clips, or the selection's, go onto the page's
/// drag (`crate::ui::drag_out`).
pub(in crate::ui) fn drag(ctx: &Context, page: &Page<'_>, clip: ClipId) {
    let clips = chosen_with(page, clip);
    crate::ui::drag_out::carry(ctx, &clips);
}

/// What a storage offered in a menu runs for every clip it was offered for and that takes it now,
/// each on its own (module doc); where that is none, the user hears that it is gone.
fn stored(page: &Page<'_>, view: &mut View<'_>, whose: &Whose) {
    let Some(copies) = view.copies else { return };
    let mut clips = menu::clips_in(&whose.about);
    clips.retain(|&clip| page.model.entry(clip).is_some() && takes(copies, clip, whose));
    if let Some(places) = page.places.filter(|_| clips.is_empty()) {
        let storage = copies.storages().into_iter().find(|own| own.id == whose.addon);
        places.says_gone(&storage.map_or_else(|| whose.addon.clone(), |own| own.addon));
    }
    let asks = clips.into_iter().map(|clip| AddonAsk {
        clip,
        addon: whose.addon.clone(),
        action: whose.contribution.clone(),
        then_delete: None,
        job: whose.job,
    });
    view.actions.extend(asks.map(Action::Addon));
}

/// "Try again" on `clip`'s failed upload: its add-on's upload again (`super::UPLOAD_NOW`).
fn retry(view: &mut View<'_>, clip: ClipId) {
    if let Some(live) = view.copies.and_then(|copies| copies.live(clip)) {
        view.actions.push(Action::Addon(AddonAsk {
            clip,
            addon: live.addon,
            action: super::UPLOAD_NOW.to_owned(),
            then_delete: None,
            job: None,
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
            let rect = |other| Some((other, layout.tile_rect(other, Pos2::ZERO)?.0));
            nearest(at, step == Step::Up, layout.places().filter_map(rect))
        }
    }
}

/// Which of `all` stands in the row above `at` (`is_up`) or below it, nearest in its column.
pub(super) fn nearest<T>(at: Pos2, is_up: bool, all: impl Iterator<Item = (T, Rect)>) -> Option<T> {
    let is_beyond = |y: f32| if is_up { y < at.y - 1.0 } else { y > at.y + 1.0 };
    let beyond = all.filter(|(_, rect)| is_beyond(rect.center().y));
    let nearest = beyond.min_by(|(_, a), (_, b)| {
        let key = |rect: &Rect| ((rect.center().y - at.y).abs(), (rect.center().x - at.x).abs());
        key(a).partial_cmp(&key(b)).unwrap_or(Ordering::Equal)
    });
    nearest.map(|(own, _)| own)
}

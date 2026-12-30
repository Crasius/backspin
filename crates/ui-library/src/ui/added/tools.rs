//! What stands at the right end of the row over the wall: how the picked game's clips are grouped,
//! by one of its add-ons or by day, and the buttons add-ons put there (`Place::WallTool`), which
//! run with the clips the wall shows and the filter it shows them by. The search is no part of
//! that: it is a moment's typing. The row takes no room where there is neither. A tool that needs
//! the filter stands in the filter's popover instead ([`on_filter`]).

use std::rc::Rc;

use backspin_contract::clip::{ClipId as Id, Origin};
use backspin_contract::link::{About, ShownWall};
use backspin_contract::place::{Kept, MomentFilter, Place, WallFilter};
use bsp_groups::Row;
use bsp_i18n::t;
use bsp_model::clip::{ClipKind, FacetKind, kinds};
use egui::{Align, Layout, Rect, Ui};
use ui_theme::theme::icons::Icon;
use ui_theme::theme::tokens;
use ui_view::Added;
use ui_view::menu::{Choice, Line, Whose};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::dropdown::{self, Look};
use ui_widgets::controls::tabs::{self, Segments};

use super::buttons;
use crate::logic::moment::Moment;
use crate::logic::place::Where;
use crate::ui::Page;
use crate::ui::tile::Ask;

/// The most groupings that stand beside each other; more go into a list.
const MOST_BESIDE: usize = 3;
const LIST_WIDTH: f32 = tokens::PANEL_DROPDOWN_WIDTH;
const GAP: f32 = tokens::SPACE_S;

/// What the row holds this frame.
pub(in crate::ui) struct Tools {
    /// The picked game, its groupings and the place of the one in use; the last place is by day.
    grouping: Option<(String, Vec<Rc<Added>>, usize)>,
    buttons: Vec<Row<Rc<Added>>>,
}

/// What the row holds, if anything (module doc).
pub(in crate::ui) fn of(page: &Page<'_>) -> Option<Tools> {
    let places = page.places?;
    let game = page.filter.game.as_ref().map(bsp_model::game::GameId::as_str);
    let grouping = game.and_then(|game| {
        let (offered, at) = page.state.added.walls.choices_of(places, game)?;
        Some((game.to_owned(), offered, at))
    });
    let mut buttons = places.at(&Place::WallTool, game);
    if page.derived.order().is_empty() {
        buttons.clear();
    }
    buttons.retain(|added| !added.contribution.needs_filter);
    let buttons = buttons::rows(&buttons, |own| !own.contribution.alone.is_empty());
    (grouping.is_some() || !buttons.is_empty()).then_some(Tools { grouping, buttons })
}

/// What add-ons do with the filter alone, and whether each can now
/// ([`Contribution::needs_filter`](backspin_contract::place::Contribution::needs_filter)).
pub(in crate::ui) fn on_filter(page: &Page<'_>) -> Vec<(Rc<Added>, bool)> {
    let game = page.filter.game.as_ref().map(bsp_model::game::GameId::as_str);
    let mut own = page.places.map(|places| places.at(&Place::WallTool, game)).unwrap_or_default();
    own.retain(|added| added.contribution.needs_filter);
    let is_narrowed = page.filter.narrowings().next().is_some();
    let lists = &page.state.added.lists;
    let can = |added: Rc<Added>| {
        let takes = is_narrowed && lists.takes_new(&added.addon);
        (added, takes)
    };
    own.into_iter().map(can).collect()
}

/// Runs a wall tool on what the wall shows.
pub(in crate::ui) fn run(page: &Page<'_>, added: &Added) {
    let Some(places) = page.places else { return };
    places.wall_shows(wall(page));
    places.run(added, About::Wall);
}

/// What the wall shows, as add-ons hear of it.
fn wall(page: &Page<'_>) -> ShownWall {
    let own = page.filter.own.as_ref().filter(|own| !own.key.is_empty());
    let shown = own.map(|own| own.key.clone());
    ShownWall {
        filter: WallFilter { shown, ..wall_filter(page) },
        shown_by: own.map(|own| own.addon.clone()),
        clips: page.order().iter().map(|clip| Id(clip.as_u128())).collect(),
        all: u32::try_from(page.model.shown().len()).unwrap_or(u32::MAX),
    }
}

impl Tools {
    fn labels(&self) -> Vec<&str> {
        let titles = self.grouping.iter().flat_map(|(_, offered, _)| offered);
        titles.map(|added| added.contribution.title.as_str()).chain([t!("wall.by_day")]).collect()
    }

    /// The width the row needs for them.
    pub fn width(&self, ui: &Ui) -> f32 {
        let own = self.grouping.as_ref().map(|(_, offered, at)| {
            if offered.len() < MOST_BESIDE {
                tabs::segmented_width(ui, Segments::Row, &self.labels(), *at)
            } else {
                LIST_WIDTH
            }
        });
        let buttons = self.buttons.iter().map(|row| button(row).width(ui));
        own.into_iter().chain(buttons).map(|width| width + GAP).sum::<f32>() - GAP
    }
}

/// The page's filter in the words of the add-ons.
fn wall_filter(page: &Page<'_>) -> WallFilter {
    let (filter, sub) = (&*page.filter, &page.filter.sub);
    let session = FacetKind::ALL.into_iter().filter_map(|kind| {
        let name = match kind {
            FacetKind::Mode => "mode",
            FacetKind::Map => "map",
            FacetKind::Scenario => "scenario",
        };
        Some((name.to_owned(), sub.facet(kind)?.to_owned()))
    });
    WallFilter {
        game: filter.game.as_ref().map(|game| game.as_str().to_owned()),
        moment: sub.moment.as_ref().map(|moment| at_least(page, moment)),
        tag: filter.tag.clone(),
        origin: sub.saved_as.map(|kind| match kind {
            ClipKind::Manual => Origin::Hotkey,
            ClipKind::Auto => Origin::Auto,
            ClipKind::Recording => Origin::Recording,
            ClipKind::Export => Origin::Export,
        }),
        only_favourites: filter.favourites,
        kept: filter.place.map(|place| match place {
            Where::ThisPcOnly => Kept { is_here: true, has_copy: false },
            Where::AlsoCopied => Kept { is_here: true, has_copy: true },
            Where::OnlyCopy => Kept { is_here: false, has_copy: true },
        }),
        session: session.collect(),
        shown: None,
    }
}

/// "3K" is at least three of the kind it counts; any other moment is one of its own. What a kind
/// counts is read from every clip there is: the wall may show none, and new ones are still to come.
fn at_least(page: &Page<'_>, moment: &Moment) -> MomentFilter {
    let counted = page
        .model
        .shown()
        .iter()
        .find_map(|own| kinds::find(&own.sidecar.kinds, &moment.kind)?.streak_of.clone());
    match (counted, moment.value) {
        (Some(kind), Some(at_least)) => MomentFilter { kind, at_least },
        _ => MomentFilter { kind: moment.kind.clone(), at_least: 1 },
    }
}

/// The button of a tool, or of a group of them.
fn button(row: &Row<Rc<Added>>) -> Button<'_> {
    let (words, icon) = match row {
        Row::One { what, is_alone } => {
            let own = &what.contribution;
            let has_own = *is_alone && !own.alone.is_empty();
            (if has_own { &own.alone } else { &own.title }, own.icon.as_ref())
        }
        Row::Group { word, icon, .. } => (word, icon.as_ref()),
    };
    buttons::with_icon(Button::subtle(words).small(), icon)
}

/// A tool as a line under the button of its group.
fn line(added: &Added) -> Line<Ask> {
    let whose = Whose {
        addon: added.addon.clone(),
        contribution: added.contribution.id.clone(),
        about: About::Wall,
    };
    let own = &added.contribution;
    let line = Line::new(&own.title, Ask::Added(Choice { whose, entry: None }));
    Line { icon: own.icon.as_ref().and_then(|icon| Icon::named(&icon.0)), ..line }
}

/// Draws `tools` at the right end of `row`, and does what the user picks.
pub(in crate::ui) fn show(ui: &mut Ui, row: Rect, page: &mut Page<'_>, tools: &Tools) {
    let mut chosen = None;
    ui_widgets::within(ui, row, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            if let Some((_, offered, at)) = &tools.grouping {
                let (labels, mut picked) = (tools.labels(), *at);
                let has_changed = if offered.len() < MOST_BESIDE {
                    tabs::segmented(ui, Segments::Row, &labels, &mut picked)
                } else {
                    let look = Look::Panel(LIST_WIDTH);
                    dropdown::choose(ui, look, &labels, &mut picked, t!("wall.grouping"))
                };
                chosen = has_changed.then_some(picked);
            }
            for own in tools.buttons.iter().rev() {
                if let Row::Group { rows, .. } = own {
                    let (choice, _) = buttons::group(ui, button(own), rows, &line);
                    if let (Some(choice), Some(places)) = (choice, page.places) {
                        places.wall_shows(wall(page));
                        places.choose(&choice);
                    }
                } else if button(own).show(ui).clicked()
                    && let Row::One { what, .. } = own
                {
                    run(page, what);
                }
            }
        });
    });
    if let (Some(picked), Some((game, offered, _))) = (chosen, &tools.grouping) {
        let added = offered.get(picked).map(Rc::as_ref);
        page.state.added.walls.choose(game, added);
        ui.ctx().request_repaint();
    }
}

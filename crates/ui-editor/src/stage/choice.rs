//! Which layers of add-ons stand over the open clip: the user's switches
//! ([`bsp_model::clip::layers`]) and the Viewer's Overlay section that shows them.
//!
//! ```text
//! Overlay            Save with overlay  [switch]
//! [ This clip              v ]             Reset
//! Mouse trail                       [=]  [switch]
//! Keys                              [=]  [switch]
//! ```
//!
//! - **The head's switch** is the one for all layers; T and the input lane's switch set the same.
//! - **For whom.** The list chooses whose switches the section shows and sets: the clip's, those of
//!   its game or those for all games. The picture shows the same, so the user sees what they set.
//!   Another clip starts at its own again.
//! - **Reset** takes the switches of the clip or of its game away, which then follow the next wider
//!   ones. Its room stays while there is nothing to reset, so the list never moves.
//! - **A layer's row** has the button that opens its look (`super::layer_look`), where its add-on
//!   has settings for one.
//! - **The section is there** while a layer can stand over the clip. One that draws from recorded
//!   input is not there for a clip without it ([`over`]).
//! - **Saving** is the overlay's (`super::overlay`, One saving model): the clip's go into its
//!   sidecar, the others to the app ([`super::EditorAction::LayerDefaults`]).

use std::rc::Rc;

use backspin_contract::place::Place;
use bsp_i18n::t;
use bsp_model::clip::Sidecar;
use bsp_model::clip::layers::{Layers, Own, Whose};
use bsp_model::settings::LayerSettings;
use egui::{Rect, Sense, Ui, pos2, vec2};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::{Added, Places};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::controls::{dropdown, toggles};

use super::jobs::Op;
use super::overlay::{Removal, export};
use super::parts::{self, SIDE_PAD};
use super::session::{Cut, Delete, Session};
use super::viewer::{DETAIL_ROW, detail_heading};
use super::{Editor, EditorAction, Stage, layer_look, overlay};

const GAP: f32 = tokens::GAP_10;

/// The open clip's own switches and whose the section shows.
pub(super) struct Choice {
    /// As the user has them now; `None` follows the game's or those for all.
    own: Option<Layers>,
    /// Those in the sidecar, once the write on its way has landed.
    written: Option<Layers>,
    is_writing: bool,
    scope: Whose,
}

impl Choice {
    pub fn of(sidecar: &Sidecar) -> Self {
        let own = sidecar.own_layers();
        Self { written: own.clone(), own, is_writing: false, scope: Whose::Clip }
    }

    /// What the clip's file is to say of them; the same as before while the user changed nothing.
    pub fn to_save(&self, sidecar: &Sidecar) -> Own {
        if self.own == sidecar.own_layers() {
            return sidecar.layers.clone();
        }
        self.own.clone().map_or(Own::Follows, Own::These)
    }

    /// The switches the clip shows while the section stands at its scope.
    fn shown(&self, sidecar: &Sidecar, defaults: &LayerSettings) -> Layers {
        match self.scope {
            Whose::Clip => defaults.shown(self.own.as_ref(), &sidecar.game),
            Whose::Game => defaults.shown(None, &sidecar.game),
            Whose::All => defaults.all.clone().unwrap_or_default(),
        }
    }

    /// Whether there is something to reset at its scope.
    fn is_own(&self, sidecar: &Sidecar, defaults: &LayerSettings) -> bool {
        match self.scope {
            Whose::Clip => self.own.is_some(),
            Whose::Game => defaults.games.contains_key(&sidecar.game),
            Whose::All => false,
        }
    }

    /// Whose switches and looks the panel shows.
    pub const fn scope(&self) -> Whose {
        self.scope
    }

    fn set(&mut self, sidecar: &Sidecar, defaults: &mut LayerSettings, layers: Option<Layers>) {
        let game = &sidecar.game;
        match (self.scope, layers) {
            (Whose::Clip, layers) => self.own = layers,
            (Whose::Game, Some(layers)) => {
                defaults.games.insert(game.clone(), layers);
            }
            (Whose::Game, None) => {
                defaults.games.remove(game);
            }
            (Whose::All, layers) => defaults.all = Some(layers.unwrap_or_default()),
        }
    }
}

/// The layers that can stand over the clip of `session`.
pub(super) fn over(places: &Places, session: &Session) -> Vec<Rc<Added>> {
    let all = places.at(&Place::Overlay, Some(session.entry.sidecar.game.as_str())).into_iter();
    all.filter(|added| !added.contribution.needs_input || session.overlay.is_some()).collect()
}

/// The switches the open clip shows now.
pub(super) fn shown(session: &Session, defaults: &LayerSettings) -> Layers {
    session.choice.shown(&session.entry.sidecar, defaults)
}

/// Changes the switches the section stands at.
pub(super) fn change(
    session: &mut Session,
    defaults: &mut LayerSettings,
    change: impl FnOnce(&mut Layers),
) {
    let mut layers = shown(session, defaults);
    change(&mut layers);
    session.choice.set(&session.entry.sidecar, defaults, Some(layers));
}

/// T: the switch for all layers, or that of the overlay the app draws where no add-on does.
pub(super) fn toggle(editor: &mut Editor) {
    if editor.layers.over.is_empty() {
        overlay::toggle(editor);
    } else if let Some(session) = editor.session.as_mut() {
        change(session, &mut editor.layer_defaults, |layers| layers.on = !layers.on);
    }
}

/// Writes what the user changed, as `super::overlay::flush` does.
pub(super) fn flush(editor: &mut Editor, is_leaving: bool) {
    if editor.layer_defaults != editor.layers_told {
        editor.layers_told.clone_from(&editor.layer_defaults);
        let defaults = Box::new(editor.layer_defaults.clone());
        editor.actions.push(EditorAction::LayerDefaults(defaults));
    }
    let Some(session) = editor.session.as_mut() else { return };
    let is_removing =
        session.overlay.as_ref().is_some_and(|overlay| overlay.removal == Removal::Writing);
    if session.delete == Delete::Writing || session.cut == Cut::Writing || is_removing {
        return;
    }
    let choice = &mut session.choice;
    if (choice.is_writing && !is_leaving) || choice.own == choice.written {
        return;
    }
    choice.written.clone_from(&choice.own);
    choice.is_writing = true;
    let op = Op::Layers(choice.own.clone().map_or(Own::Follows, Own::These));
    editor.writes.push(&session.entry, op, (&editor.env.spawner, &editor.done));
}

/// The write landed, or failed: then the file's stand again.
pub(super) fn settled(session: &mut Session, is_written: bool) {
    session.choice.is_writing = false;
    if !is_written {
        let own = session.entry.sidecar.own_layers();
        session.choice.written.clone_from(&own);
        session.choice.own = own;
    }
}

/// The section (module doc).
pub(super) fn section(ui: &mut Ui, stage: &mut Stage<'_>) {
    let layers = shown(stage.session, stage.layer_defaults);
    let size = tokens::SWITCH_COMPACT;
    let head = detail_heading(ui, t!("overlay.name"));
    let centre = pos2(head.right() - SIDE_PAD - size.x / 2.0, head.center().y);
    let place = Rect::from_center_size(centre, size);
    let room = Rect::from_min_max(head.min, pos2(place.left() - GAP, head.bottom()));
    export::head(ui, stage, room);
    let mut is_on = layers.on;
    let switch = ui_widgets::within(ui, place, |ui| {
        toggles::switch_compact(ui, &mut is_on, t!("layers.show"))
    });
    if switch.on_hover_text(t!("layers.show_key")).changed() {
        change(stage.session, stage.layer_defaults, |layers| layers.on = is_on);
    }
    let session = &*stage.session;
    let is_own = session.choice.is_own(&session.entry.sidecar, stage.layer_defaults);
    if whose(ui, stage, is_own) {
        let session = &mut *stage.session;
        session.choice.set(&session.entry.sidecar, stage.layer_defaults, None);
    }
    let addons = stage.painter.as_ref().map(|painter| painter.places.addons());
    for added in stage.layers.over.clone() {
        let (addon, contribution) = (added.addon.as_str(), added.contribution.id.as_str());
        let mut is_in = layers.has(addon, contribution);
        let mut addons = addons.iter().flat_map(|all| all.iter());
        let has_look = layer_look::has_look(addons.find(|own| own.package.id == added.addon));
        let (turned, opens) = row(ui, title_of(&added), &mut is_in, has_look);
        if opens {
            stage.session.looks.show(&added);
        }
        if turned {
            change(stage.session, stage.layer_defaults, |layers| {
                layers.put((addon, contribution), is_in);
            });
        }
    }
    export::show(ui, stage);
}

/// What a layer is called.
pub(super) fn title_of(added: &Added) -> &str {
    match added.contribution.title.as_str() {
        "" => added.addon_name.as_str(),
        title => title,
    }
}

/// Whose switches or looks they are, and "Reset" while there is something to reset; whether it was
/// clicked.
pub(super) fn whose(ui: &mut Ui, stage: &mut Stage<'_>, is_own: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), DETAIL_ROW), Sense::hover());
    let inner = rect.shrink2(vec2(SIDE_PAD, 0.0));
    let reset = buttons::inline_action_width(ui, t!("overlay.reset"));
    let list = Rect::from_min_max(inner.min, pos2(inner.right() - reset - GAP, inner.bottom()));
    let session = &mut *stage.session;
    let sidecar = &session.entry.sidecar;
    let scopes = [Whose::Clip, Whose::Game, Whose::All];
    let options = [t!("overlay.this_clip"), sidecar.game_name.as_str(), t!("overlay.all_games")];
    let mut chosen = scopes.iter().position(|own| *own == session.choice.scope).unwrap_or(0);
    let picked = ui_widgets::within(ui, list, |ui| {
        ui.horizontal_centered(|ui| {
            let look = dropdown::Look::Panel(list.width());
            dropdown::choose(ui, look, &options, &mut chosen, t!("layers.whose"))
        })
        .inner
    });
    let mut is_reset = false;
    if is_own {
        let right = pos2(inner.right(), inner.center().y);
        let words = (t!("overlay.reset"), t!("layers.reset"));
        let asked = buttons::inline_action(ui, right, words, true);
        is_reset = asked.on_hover_text(t!("layers.reset")).clicked();
    }
    if picked && let Some(scope) = scopes.get(chosen) {
        session.choice.scope = *scope;
    }
    is_reset
}

/// A layer's name, the button for its look where it has one, and its switch; whether the user
/// turned the switch, and whether they opened the look.
fn row(ui: &mut Ui, title: &str, is_in: &mut bool, has_look: bool) -> (bool, bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), DETAIL_ROW), Sense::hover());
    let inner = rect.shrink2(vec2(SIDE_PAD, 0.0));
    let size = tokens::SWITCH_COMPACT;
    let mut words = inner.with_max_x(inner.right() - size.x - GAP);
    let mut opens = false;
    if has_look {
        let named = t!("layers.look_of", name = title);
        let button = Button::icon_small(icons::SLIDERS_HORIZONTAL, &named);
        let room = words.with_min_x(words.right() - button.width(ui));
        opens = ui_widgets::within(ui, room, |ui| {
            ui.horizontal_centered(|ui| button.show(ui).clicked()).inner
        });
        words.max.x = room.left() - GAP;
    }
    let ink = theme::palette(ui.ctx()).text_primary;
    ui_widgets::within(ui, words, |ui| {
        ui.horizontal_centered(|ui| {
            parts::words(ui, title, (TypeRole::Body.font(), ink), words.width());
        });
    });
    let centre = pos2(inner.right() - size.x / 2.0, inner.center().y);
    let place = Rect::from_center_size(centre, size);
    let turned = ui_widgets::within(ui, place, |ui| toggles::switch_compact(ui, is_in, title));
    (turned.changed(), opens)
}

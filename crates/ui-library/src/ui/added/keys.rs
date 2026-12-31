//! The keys of the add-ons' entries in a clip's menu, wherever that is closed.
//!
//! - They work on the clip with the keyboard, or the selection it is in. With no clip under the
//!   keyboard one works on the selection for an entry that has a button in the selection's bar
//!   (`super::buttons`).
//! - What an add-on puts into the menu of a clip only its answer about that clip says, its keys
//!   too. So it is asked as the keyboard comes to the clip, and what it says is kept there while
//!   the keyboard stays ([`Places::ahead`]). While a key is held nobody is asked: the user walks
//!   over the wall.

use backspin_contract::place::Does;
use backspin_contract::view::MenuEntry;
use egui::{Context, Event, Rect, Ui, Vec2};
use ui_view::menu::Choice;
use ui_view::menu::clips::{self, Clips, Target};
use ui_view::{Added, KeyTurn, Places};

use super::menu;
use crate::ui::Page;

/// Runs the entry whose key is pressed, of those that are `asked` now.
pub(in crate::ui) fn take(ui: &Ui, page: &mut Page<'_>, asked: KeyTurn) {
    let Some(places) = page.places else { return };
    let ctx = ui.ctx();
    let is_busy = page.is_covered || page.state.confirming.is_some() || page.state.grid.has_menu;
    if !ui.is_enabled() || ui_theme::keys::is_typing(ctx) || is_busy {
        return;
    }
    let is_press = |event: &Event| matches!(event, Event::Key { pressed: true, .. });
    let (is_pressed, is_held) =
        ctx.input(|input| (input.events.iter().any(is_press), !input.keys_down.is_empty()));
    let focused = page.state.grid.focused(ctx);
    let is_ahead = focused.is_some() && !is_held && asked == KeyTurn::Last;
    if !is_pressed && !is_ahead {
        return;
    }
    let picked = crate::ui::card::answer::picked(page);
    let target = match focused {
        Some(clip) => picked.around(places, page.model, clip),
        None => picked.target(places),
    };
    if target.clips.ids.is_empty() {
        return;
    }
    if !is_pressed {
        clips::ask_for_keys(&target);
        return;
    }
    for added in target.added() {
        let own = &added.contribution;
        // Without a clip under the keyboard only what has a button in the bar takes the selection.
        let is_in_reach =
            focused.is_some() || own.in_selection_bar.is_some() || own.does == Does::Asks;
        let choice = is_in_reach.then(|| pressed(ctx, &target, &added, asked)).flatten();
        let Some(choice) = choice else { continue };
        let owner = match focused {
            Some(clip) => menu::stands_at(ctx, page.state.grid.id_of(clip)),
            None => (Rect::from_center_size(ctx.content_rect().center(), Vec2::ZERO), None),
        };
        menu::choose((places, page.model), &choice, owner);
        return;
    }
}

/// The entry of `added` whose key is pressed.
fn pressed(ctx: &Context, target: &Target<'_>, added: &Added, asked: KeyTurn) -> Option<Choice> {
    let own = &added.contribution;
    let clips = target.clips_of(own).filter(|_| target.can(own))?;
    if own.does == Does::Asks {
        return of_answer(ctx, target.places, (added, clips), asked);
    }
    let key = own.key.as_deref().filter(|_| own.does == Does::Runs)?;
    is_taken(ctx, key, asked).then(|| target.choice(added))
}

/// The entry whose key is pressed in what `added` said about `clips`.
fn of_answer(
    ctx: &Context,
    places: &Places,
    (added, clips): (&Added, &Clips),
    asked: KeyTurn,
) -> Option<Choice> {
    let whose = added.whose(clips.about());
    let content = places.known(added, &whose.about)?;
    let answer = places.answer_in(added, &whose.about)?;
    let entries = clips::entries(&content, added.contribution.key.as_deref());
    let action = of_entries(ctx, &entries, asked)?;
    Some(Choice { whose, entry: Some((answer, action)) })
}

fn of_entries(ctx: &Context, entries: &[MenuEntry], asked: KeyTurn) -> Option<u32> {
    entries.iter().find_map(|entry| {
        let own = entry.action.filter(|_| entry.disabled_because.is_none());
        of_entries(ctx, &entry.entries, asked)
            .or_else(|| own.filter(|_| is_taken(ctx, &entry.key, asked)))
    })
}

/// Takes the press of `key`, as an add-on writes it, where its turn is `asked`.
fn is_taken(ctx: &Context, key: &str, asked: KeyTurn) -> bool {
    ui_view::shortcut(key).is_some_and(|key| {
        KeyTurn::of(key) == asked
            && ctx.input_mut(|input| ui_theme::keys::consume_shortcut(input, key))
    })
}

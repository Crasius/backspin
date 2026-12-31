//! The buttons add-ons have over the wall and in the bar of a selection.
//!
//! One that says a group stands in it as soon as another add-on has one there too: the group is one
//! button with its word and its icon, and opens them below it. One whose group is a spot of a clip's
//! menu ([`Group::is_spot`]) stays a button of its own: a spot is no menu.
//!
//! [`Group::is_spot`]: backspin_contract::group::Group::is_spot

use std::rc::Rc;

use backspin_contract::group::Group;
use backspin_contract::limits::budget::Share;
use backspin_contract::view::Icon as Named;
use bsp_groups::{Own, Row};
use egui::{Response, Ui};
use ui_theme::theme::icons::Icon;
use ui_view::Added;
use ui_view::menu::{self, Choice, Line};
use ui_widgets::controls::buttons::Button;

use crate::ui::tile::Ask;

/// `added` as they stand beside each other; `is_whole` says which one has words for standing
/// without that of its group.
pub(in crate::ui) fn rows(
    added: &[Rc<Added>],
    is_whole: impl Fn(&Added) -> bool,
) -> Vec<Row<Rc<Added>>> {
    let own = added.iter().map(|own| Own {
        addon: &own.addon,
        addon_name: &own.addon_name,
        order: 0,
        group: own.contribution.group.as_ref().filter(|group: &&Group| !group.is_spot()),
        can_stand_alone: is_whole(own),
        size: Share::new(1, own.contribution.title.len()),
        levels: 0,
        what: Some(Rc::clone(own)),
    });
    menu::merged(own).rest()
}

/// `button` with an add-on's icon.
pub(in crate::ui) fn with_icon<'a>(button: Button<'a>, icon: Option<&Named>) -> Button<'a> {
    match icon.and_then(|icon| Icon::named(&icon.0)) {
        Some(icon) => button.with_icon(icon),
        None => button,
    }
}

/// Draws `button`, which opens `rows` below it, `line` says each; what the user picked there, and
/// the button.
pub(in crate::ui) fn group(
    ui: &mut Ui,
    button: Button<'_>,
    rows: &[Row<Rc<Added>>],
    line: &impl Fn(&Added) -> Line<Ask>,
) -> (Option<Choice>, Response) {
    let button = button.show(ui);
    if button.clicked() {
        ui_widgets::controls::menu::toggle_below(ui, &button);
    }
    let lines = |row: &Row<Rc<Added>>| row.clone().map(&|added: Rc<Added>| line(&added));
    let held = menu::held(ui, &button, || [menu::stand(rows.iter().map(lines).collect())]);
    let picked = held.and_then(|held| menu::show(ui, &button, &*held.what));
    let choice = if let Some(Ask::Added(choice)) = picked { Some(choice) } else { None };
    (choice, button)
}

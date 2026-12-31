//! The keys of the lines ([`super`], module doc).

use backspin_contract::view::{Drop, On, Spot, Value};
use egui::{Key, Modifiers, Ui};
use ui_widgets::{focus, keeps};

use super::{Line, focus_id, naming, own, set_open};
use crate::painter::Drawer;

/// The keys of the line with the focus (module doc), once the whole view is drawn.
pub(crate) fn keys(d: &mut Drawer<'_, '_>, ui: &Ui) {
    if d.stage.lines.is_empty() {
        return;
    }
    let focused = ui.memory(egui::Memory::focused);
    let Some(at) = d.stage.lines.iter().position(|line| Some(focus_id(line.id)) == focused) else {
        return;
    };
    let pressed =
        |modifiers: Modifiers, key: Key| ui.input_mut(|input| input.consume_key(modifiers, key));
    if move_line(d, ui, at, &pressed) {
        return;
    }
    let Some(line) = d.stage.lines.get(at) else { return };
    let mut next = None;
    if pressed(Modifiers::NONE, Key::ArrowDown) {
        next = Some(at + 1);
    }
    if pressed(Modifiers::NONE, Key::ArrowUp) {
        next = at.checked_sub(1);
    }
    if pressed(Modifiers::NONE, Key::ArrowLeft) {
        if line.has_lines && line.is_open {
            set_open(ui, line.id, false);
        } else {
            next = parent(&d.stage.lines, at);
        }
    }
    if pressed(Modifiers::NONE, Key::ArrowRight) {
        if line.has_lines && !line.is_open {
            set_open(ui, line.id, true);
        } else if line.has_lines {
            next = Some(at + 1);
        }
    }
    if let Some(node) = line.node.filter(|node| node.action(On::Rename).is_some())
        && keeps::take(ui.ctx(), Key::F2)
    {
        naming::start(ui, line.id, own(node).label);
    }
    if let Some(next) = next.and_then(|next| d.stage.lines.get(next)) {
        let id = focus_id(next.id);
        ui.memory_mut(|memory| memory.request_focus(id));
        if let Some(response) = ui.ctx().read_response(id) {
            response.scroll_to_me(None);
        }
        focus::use_keyboard(ui.ctx());
    }
}

/// The line that `at` is in.
fn parent(lines: &[Line<'_>], at: usize) -> Option<usize> {
    let level = lines.get(at)?.level;
    lines.get(..at)?.iter().rposition(|line| line.level < level)
}

/// The line before (`step` -1) or after `at` in the same one.
fn sibling(lines: &[Line<'_>], at: usize, is_before: bool) -> Option<usize> {
    let level = lines.get(at)?.level;
    if is_before {
        let before = lines.get(..at)?.iter().rposition(|line| line.level <= level)?;
        return (lines.get(before)?.level == level).then_some(before);
    }
    let after = at + 1 + lines.get(at + 1..)?.iter().position(|line| line.level <= level)?;
    (lines.get(after)?.level == level).then_some(after)
}

/// Alt and an arrow on the line `at`: the drop that does the same with the pointer.
fn move_line(
    d: &mut Drawer<'_, '_>,
    ui: &Ui,
    at: usize,
    pressed: &impl Fn(Modifiers, Key) -> bool,
) -> bool {
    let lines = &d.stage.lines;
    let Some((item, others)) = lines.get(at).and_then(|line| line.node?.look.carries()) else {
        return false;
    };
    let ways = [
        (Key::ArrowUp, sibling(lines, at, true), Spot::Before),
        (Key::ArrowDown, sibling(lines, at, false), Spot::After),
        (Key::ArrowRight, sibling(lines, at, true), Spot::On),
        (Key::ArrowLeft, parent(lines, at), Spot::After),
    ];
    for (key, to, spot) in ways {
        let Some(to) = to.and_then(|to| lines.get(to)) else { continue };
        let Some((node, takes)) = to.node.and_then(|own| Some((own, own.look.takes.as_ref()?)))
        else {
            continue;
        };
        let says = if spot == Spot::On { &takes.items } else { &takes.beside };
        if !says.is_empty() && pressed(Modifiers::ALT, key) {
            let others = others.iter().map(|own| (*own).to_owned()).collect();
            let drop = Drop { item: Some(item.to_owned()), others, spot, ..Drop::default() };
            if spot == Spot::On {
                set_open(ui, to.id, true);
            }
            d.act(node, On::Drop, Value::Drop(drop));
            return true;
        }
    }
    false
}

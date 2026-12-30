use backspin_contract::view::Icon;

use crate::view::{
    Alive, Children, Click, Hover, Key, Painted, Read, Roomed, View, column, flag, icon, label,
    pressable, row,
};

/// A line that shows and hides what is below it, without asking the add-on:
/// `foldout("Details", (text(..), text(..)))`. It is folded when the view opens.
#[track_caller]
pub fn foldout(title: impl Into<String>, inside: impl Children) -> View {
    let title = title.into();
    let open = flag(format!("foldout {title}"));
    let caret = icon(Icon::CARET_RIGHT).size(14.0).turn(open.over(0.0, 90.0)).eases(140);
    let head = row((caret, label(title.clone()))).when(Hover, |look| look.opacity(0.8));
    column((
        pressable(title, head)
            .on(Click, open.flip())
            .on(Key::RIGHT, open.on())
            .on(Key::LEFT, open.off()),
        column(inside).when(open.is_off(), Roomed::gone).eases(140).cuts(),
    ))
}

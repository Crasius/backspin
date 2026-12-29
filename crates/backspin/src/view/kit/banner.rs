use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Icon, Space, Tone};

use super::{Example, example};
use crate::view::{
    Alive, Children, Painted, Roomed, View, button, column, icon, label, narrow, row, small,
};

/// Something the user should know, across the top of a page, with what can be done about it:
/// `banner(Tone::Warning, "The disk is nearly full", "12 GB are left.", button("Free some"))`.
/// Where it is narrow the buttons stand under the words.
#[track_caller]
pub fn banner(
    tone: Tone,
    title: impl Into<String>,
    words: impl Into<String>,
    does: impl Children,
) -> View {
    let sign = match tone {
        Tone::Good => Icon::CHECK_CIRCLE,
        Tone::Warning | Tone::Bad => Icon::WARNING,
        Tone::Accent | Tone::Neutral => Icon::INFO,
    };
    let color = Color::Tone(tone);
    let said = column((label(title.into()), small(words.into()).muted())).gap(2.0).grow();
    let does = does.into_views();
    let does = (!does.is_empty()).then(|| row(does).gap(Space::Small));
    let said = row((icon(sign).size(20.0).ink(color), said)).gap(Space::Medium).grow();
    row((said, does))
        .gap(Space::Medium)
        .when(narrow(480.0), Roomed::down)
        .pad(Space::Medium)
        .corners(Corners::Card)
        .fill([Color::Surface, color.faded(0.12)])
        .edge(1.0, color.faded(0.4))
}

pub(super) fn examples() -> Vec<Example> {
    let free = button("Free some").on_click(|| ());
    vec![
        example(
            "with a button",
            banner(Tone::Warning, "The disk is nearly full", "12 GB are left.", free),
        ),
        example("only words", banner(Tone::Good, "All clips are safe", "Copied just now.", ())),
    ]
}

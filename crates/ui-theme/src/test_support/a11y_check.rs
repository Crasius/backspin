//! The per-frame accessibility check (UT-03): a frame whose accessibility tree names a node with an
//! empty text or with an icon glyph fails the test that painted it.
//!
//! A screen reader speaks a node's name: its label, a label widget's value (egui puts a
//! [`Role::Label`]'s text there), its placeholder and its description. An icon font's glyph lives
//! in the private-use area and reads as nothing or as a code point (egui's own emoji-icon face
//! has some), so such a glyph never names a node; the app's icons are drawings, kept out of the
//! tree or named in words (`ui_widgets::glyph`). Text runs are left out: they mirror the
//! painted text of a field for caret navigation, and an empty field's run is empty by design.
//!
//! The check runs on egui's output of every frame (an [`egui::Plugin`] output hook), so every
//! state a walkthrough passes through is covered and the frame that broke it is the one that
//! fails.

use egui::accesskit::{Node, Role};
use egui::{Context, FullOutput};

/// Adds the check to `ctx`; each later frame's tree is checked.
pub fn install(ctx: &Context) {
    ctx.add_plugin(A11yCheck);
}

struct A11yCheck;

impl egui::Plugin for A11yCheck {
    fn debug_name(&self) -> &'static str {
        "a11y_check"
    }

    fn output_hook(&mut self, _ctx: &Context, output: &mut FullOutput) {
        let Some(update) = &output.platform_output.accesskit_update else {
            return;
        };
        let found = findings(update.nodes.iter().map(|(_, node)| node));
        assert!(
            found.is_empty(),
            "screen readers would meet an icon glyph or an empty name: {found:#?}"
        );
    }
}

/// One line per name that is empty or holds an icon glyph: role, field, text and bounds. An empty
/// placeholder or description is egui's way of having none, so only an empty label or label
/// value counts as a missing name.
pub fn findings<'a>(nodes: impl Iterator<Item = &'a Node>) -> Vec<String> {
    let mut found = Vec::new();
    for node in nodes.filter(|node| node.role() != Role::TextRun) {
        for (field, text) in names(node) {
            let is_missing = matches!(field, "label" | "value") && text.trim().is_empty();
            if is_missing || text.chars().any(is_icon_glyph) {
                let bounds = node.bounds().map(|rect| (rect.x0, rect.y0));
                found.push(format!("{:?} {field} {text:?} at {bounds:?}", node.role()));
            }
        }
    }
    found
}

/// The texts a screen reader speaks for `node`, with the field each comes from.
fn names(node: &Node) -> impl Iterator<Item = (&'static str, &str)> {
    let value = (node.role() == Role::Label).then(|| node.value()).flatten();
    [
        ("label", node.label()),
        ("value", value),
        ("placeholder", node.placeholder()),
        ("description", node.description()),
    ]
    .into_iter()
    .filter_map(|(field, text)| Some((field, text?)))
}

/// A private-use code point: where icon fonts put their glyphs.
pub fn is_icon_glyph(c: char) -> bool {
    ('\u{E000}'..='\u{F8FF}').contains(&c)
}

#[cfg(test)]
mod tests {
    use egui::accesskit::{Node, Role};

    use super::findings;

    #[test]
    fn icon_glyphs_and_empty_names_are_found() {
        let mut icon = Node::new(Role::Button);
        icon.set_label("\u{E3D0}");
        let mut empty = Node::new(Role::Label);
        empty.set_value(" ");
        let mut named = Node::new(Role::Button);
        named.set_label("Play");
        let mut run = Node::new(Role::TextRun);
        run.set_value("");
        let found = findings([&icon, &empty, &named, &run].into_iter());
        assert_eq!(found.len(), 2, "{found:#?}");
    }
}

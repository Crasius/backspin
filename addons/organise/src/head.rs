//! What stands above the wall while it shows a collection: where it is, its name and how many
//! clips, whether those of the collections in it are among them, and its rules as one sentence
//! whose values are clicked to change them ([`crate::rule`]).

use backspin::prelude::*;

use crate::Organise;
use crate::index::Index;
use crate::rule::EditRule;
use crate::rules::Rules;
use crate::sentence::Part;
use crate::tree::Id;

/// The heights of the two lines, and the room at the first one's end: for the switch with its
/// words, or for the button alone.
const TITLE: f32 = 56.0;
const LINE: f32 = 40.0;
const WITH_SWITCH: f32 = 260.0;
const BUTTON_ALONE: f32 = 48.0;

impl Organise {
    pub(crate) fn head(&self, key: &str) -> Option<View> {
        let id: Id = key.parse().ok()?;
        let index = self.index();
        let tree = self.shelf.read(|shelf| shelf.tree.clone());
        let own = tree.get(id)?;
        let mut around: Vec<&str> = tree.up_from(id).skip(1).map(|own| &*own.name).collect();
        around.reverse();
        let around =
            (!around.is_empty()).then(|| heading(format!("{} /", around.join(" / "))).muted());
        let name = (around, title(&own.name).strong(), shown_count().muted());
        let name = row(name).align(Align::Baseline).gap(Space::Medium).grow();

        let has_inside = tree.children(Some(id)).next().is_some();
        let switch = has_inside.then(|| {
            let label = t!("collections.with_subs");
            let switch = switch(self.has_inside(id)).named(label).on_change(Self::include.with(id));
            row((text(label), switch)).align(Align::Baseline).gap(Space::Small)
        });
        let more = menu("", Self::entries(id)).icon(Icon::DOTS_THREE);
        let more = more.hint(t!("collections.actions")).size(HEAD_BUTTON);
        let end_width = if has_inside { WITH_SWITCH } else { BUTTON_ALONE };
        let end = row((spacer(), switch, more)).align(Align::Baseline);
        let end = end.gap(Space::Medium).width(end_width);
        let first = row((name, end)).gap(Space::None).height(TITLE);

        let sentence = self.sentence(id, own.rules.as_ref(), &index).height(LINE);
        Some(column((first, sentence)).gap(Space::None))
    }

    /// `Clips from Counter-Strike 2 with an ace`, at its end `and 1 added by hand` and the button
    /// for one rule more.
    fn sentence(&self, id: Id, rules: Option<&Rules>, index: &Index) -> View<Picked> {
        let start = if rules.is_some() { t!("rule.clips") } else { t!("collections.only_by_hand") };
        let phrases = rules.into_iter().flat_map(|rules| {
            Part::of(rules).map(|part| {
                let words = (part.lead(), part.value(rules, index));
                let hint = t!("collections.change_rule", rule = part.name());
                Phrase { hint, ..phrase(part.key(), words, part.name()) }
            })
        });
        let by_hand = Some(index.by_hand(id)).filter(|count| *count > 0 && rules.is_some());
        let by_hand = by_hand.map(|count| text(t!("collections.by_hand", count)).muted());
        let add = button(t!("collections.add_rule")).icon(Icon::PLUS).quiet();
        let add = add.on_click(Self::add_rule.with(id));
        let can_change = self.can_change();
        let add = if can_change { add } else { add.disabled("") };
        let line = sentence(start, phrases, (by_hand, add)).icon(Icon::FUNNEL_SIMPLE);
        if can_change { line.on_pick(Self::open_rule.with(id)) } else { line }
    }

    fn include(&self, id: Id, is_on: bool) {
        self.alone.update(|own| {
            own.0.retain(|own| *own != id);
            if !is_on {
                own.0.push(id);
            }
        });
    }

    fn add_rule(&self, id: Id) {
        sheet::popup("", EditRule::new(id, None));
    }

    fn open_rule(&self, id: Id, picked: Picked) {
        sheet::popup("", EditRule::new(id, Part::read(&picked.key)));
    }
}

/// The square of a button in the head.
const HEAD_BUTTON: f32 = 34.0;

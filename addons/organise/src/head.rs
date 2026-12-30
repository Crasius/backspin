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
const TITLE_HEIGHT: f32 = 56.0;
const SENTENCE_HEIGHT: f32 = 40.0;
const WIDTH_WITH_SWITCH: f32 = 260.0;
const WIDTH_OF_BUTTON_ALONE: f32 = 48.0;
/// The square of a button in the head.
const HEAD_BUTTON: f32 = 34.0;

impl Organise {
    pub(crate) fn head(&self, key: &str) -> Option<View> {
        let id: Id = key.parse().ok()?;
        let tree = self.shelf.read(|shelf| shelf.tree.clone());
        let collection = tree.get(id)?;

        let parent_path =
            collection.parent.map(|parent| heading(format!("{} /", tree.path(parent))).muted());
        let name = row((parent_path, title(&collection.name).strong(), shown_count().muted()))
            .align(Align::Baseline)
            .gap(Space::Medium)
            .grow();

        let has_inside = tree.children(Some(id)).next().is_some();
        let actions = menu("", Self::entries(id))
            .icon(Icon::DOTS_THREE)
            .hint(t!("collections.actions"))
            .size(HEAD_BUTTON);
        let end_width = if has_inside { WIDTH_WITH_SWITCH } else { WIDTH_OF_BUTTON_ALONE };
        let end = row((spacer(), has_inside.then(|| self.inside_switch(id)), actions))
            .align(Align::Baseline)
            .gap(Space::Medium)
            .width(end_width);

        let title_line = row((name, end)).gap(Space::None).height(TITLE_HEIGHT);
        let sentence = self.sentence(id, collection.rules.as_ref()).height(SENTENCE_HEIGHT);
        Some(column((title_line, sentence)).gap(Space::None))
    }

    /// Whether the wall has the clips of the collections in this one too.
    fn inside_switch(&self, id: Id) -> View {
        let label = t!("collections.with_subs");
        let switch = switch(self.has_clips_from_inside(id))
            .named(label)
            .on_change(Self::include_clips_from_inside.with(id));
        row((text(label), switch)).align(Align::Baseline).gap(Space::Small)
    }

    /// `Clips from Counter-Strike 2 with an ace`, at its end `and 1 added by hand` and the button
    /// for one rule more.
    fn sentence(&self, id: Id, rules: Option<&Rules>) -> View<Picked> {
        let index = self.index();
        let start = if rules.is_some() { t!("rule.clips") } else { t!("collections.only_by_hand") };
        let phrases = rules.map(|rules| rule_phrases(rules, &index)).unwrap_or_default();

        let count = index.count_by_hand(id);
        let by_hand =
            (rules.is_some() && count > 0).then(|| text(t!("collections.by_hand", count)).muted());
        let add_rule = button(t!("collections.add_rule"))
            .icon(Icon::PLUS)
            .quiet()
            .on_click(Self::add_rule.with(id));

        if self.can_change() {
            sentence(start, phrases, (by_hand, add_rule))
                .icon(Icon::FUNNEL_SIMPLE)
                .on_pick(Self::open_rule.with(id))
        } else {
            sentence(start, phrases, (by_hand, add_rule.disabled(""))).icon(Icon::FUNNEL_SIMPLE)
        }
    }

    fn include_clips_from_inside(&self, id: Id, is_on: bool) {
        self.alone.update(|alone| {
            alone.0.retain(|alone_id| *alone_id != id);
            if !is_on {
                alone.0.push(id);
            }
        });
    }

    fn add_rule(&self, id: Id) {
        sheet::popup("", EditRule::new(id, None));
    }

    fn open_rule(&self, id: Id, phrase: Picked) {
        sheet::popup("", EditRule::new(id, Part::from_key(&phrase.key)));
    }
}

fn rule_phrases(rules: &Rules, index: &Index) -> Vec<Phrase> {
    let phrase_of = |part: Part| {
        let words = (part.lead(), part.value(rules, index));
        let hint = t!("collections.change_rule", rule = part.name());
        Phrase { hint, ..phrase(part.key(), words, part.name()) }
    };
    Part::set_in(rules).map(phrase_of).collect()
}

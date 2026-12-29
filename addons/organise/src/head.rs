//! What stands above the wall while it shows a collection: where it is, how many clips, and its
//! rules as one sentence whose values are clicked to change them.

use backspin::prelude::*;

use crate::rail::Key;
use crate::rules::{Known, Offer, Part, Rules};
use crate::tree::Id;
use crate::{Organise, count_of};

impl Organise {
    pub(crate) fn head(&self, key: &str) -> Option<View> {
        let Some(Key::Collection(id)) = Key::read(key) else { return None };
        let clips = clips::find().all();
        let shown = self.shown();
        let tree = self.shelf.read(|shelf| shelf.tree.clone());
        let own = tree.get(id)?;
        let count = shown.clips(id).len();

        let path = tree.path(id);
        let around = path.strip_suffix(&own.name).filter(|around| !around.is_empty());
        let has_inside = tree.children(Some(id)).next().is_some();
        let inside = has_inside.then(|| {
            let switch = toggle(&!own.only_own).hint("Include the collections inside");
            row((small("Include the collections inside"), switch.on_change(Self::include.with(id))))
        });
        let name = row((
            around.map(|around| text(around.trim_end()).muted()),
            title(&own.name).one_line(),
            text(count_of(count)).muted(),
            spacer(),
            inside,
            menu("", Self::entries(id)).icon(Icon::DOTS_THREE).hint("Collection actions"),
        ));

        let rules = own.rules.clone().unwrap_or_default();
        let nothing = (count == 0).then(|| {
            let how = "Select clips and press C, or drag them onto it in the list. \
                       A rule fills it by itself.";
            empty(Icon::STACK, format!("{} has no clips yet", own.name), how)
        });
        Some(column((name, sentence(id, &rules, &Known::of(&clips), shown.by_hand(id)), nothing)))
    }

    fn include(&self, id: Id, is_on: bool) -> Result {
        self.change(|tree| tree.set_only_own(id, !is_on))
    }

    fn change_rules(&self, id: Id, change: impl FnOnce(&mut Rules)) -> Result {
        self.change(|tree| {
            let own = tree.get(id).and_then(|own| own.rules.clone());
            let mut rules = own.unwrap_or_default();
            change(&mut rules);
            tree.set_rules(id, rules)
        })
    }

    /// Starts a rule with the value that is used most, and opens its list.
    fn add_rule(&self, (id, part): (Id, Part)) -> Result {
        let known = Known::of(&clips::find().all());
        self.change_rules(id, |rules| {
            if let Some(first) = rules.offers(part, &known).first() {
                rules.switch(part, &first.key);
            }
        })?;
        self.edit_rule((id, part));
        Ok(())
    }

    fn edit_rule(&self, (id, part): (Id, Part)) {
        sheet::popup(part.name(), EditRule { id, part });
    }
}

/// `Clips from Counter-Strike 2 with an ace` · `and 1 added by hand` · `Rule`
fn sentence(id: Id, rules: &Rules, known: &Known, by_hand: usize) -> View {
    let parts = rules.sentence(known);
    let words = if parts.is_empty() { "Only clips you add" } else { "Clips" };
    let parts: Vec<View> = parts
        .iter()
        .flat_map(|(part, lead, value)| {
            let value = button(value).quiet().hint(format!("Change the rule “{}”", part.name()));
            let edit = Organise::edit_rule.with((id, *part));
            [text(*lead).muted(), value.on_click(edit)]
        })
        .collect();
    let by_hand = (by_hand > 0 && !parts.is_empty())
        .then(|| text(format!("and {by_hand} added by hand")).muted());
    let add = rules.free(known);
    let add = add.into_iter().map(|part| entry(part.name(), Organise::add_rule.with((id, part))));
    let add = menu("Rule", add).icon(Icon::PLUS).hint("Add a rule");
    row((
        icon(Icon::FUNNEL_SIMPLE).muted(),
        wrap((text(words).muted(), parts, by_hand)).gap(Space::Tiny),
        spacer(),
        add,
    ))
}

/// One rule of a collection, in a small sheet at its value.
struct EditRule {
    id: Id,
    part: Part,
}

impl Sheet for EditRule {
    fn view(&self) -> View {
        let organise = inject::<Organise>();
        let tree = organise.shelf.read(|shelf| shelf.tree.clone());
        let rules = tree.get(self.id).and_then(|own| own.rules.clone()).unwrap_or_default();
        let known = Known::of(&clips::find().all());
        let offers = rules.offers(self.part, &known);
        let remove = button("Remove this rule").icon(Icon::TRASH).quiet().on_click(Self::remove);
        column((self.values(offers), self.more(&rules, &known), remove))
    }
}

impl EditRule {
    /// What can be many has a field to find it; of a few each has its box.
    fn values(&self, offers: Vec<Offer>) -> Vec<View> {
        if matches!(self.part, Part::Games | Part::Moments | Part::Tags) {
            let rows = offers.into_iter().map(|own| pick_row(own.key, own.label, own.is_on));
            return vec![picker("Find in list", rows).on_pick(Self::picked).into_view()];
        }
        let boxes = offers.into_iter().map(|own| {
            check(own.label, &own.is_on).on_change(Self::checked.with(own.key)).into_view()
        });
        boxes.collect()
    }

    /// How many of a moment, and whether a clip needs all of the tags.
    fn more(&self, rules: &Rules, known: &Known) -> Vec<View> {
        match self.part {
            Part::Moments => {
                let named = rules.offers(Part::Moments, known);
                let line = |rule: &crate::rules::MomentRule| {
                    let own = named.iter().find(|own| own.key == rule.kind);
                    let label = own.map_or(&rule.kind, |own| &own.label);
                    let count = f64::from(rule.at_least.max(1));
                    let least = number(&count, 1.0..=99.0);
                    let least = least.on_change(Self::at_least.with(rule.kind.clone()));
                    setting(format!("{label}, at least"), least)
                };
                rules.events.iter().map(line).collect()
            }
            Part::Tags if rules.has(Part::Tags) => {
                let chosen = usize::from(rules.asks_all_tags());
                let all = segments(["Any of them", "All of them"], &chosen);
                vec![all.on_change(Self::all_tags).into_view()]
            }
            _ => Vec::new(),
        }
    }

    fn change(&self, change: impl FnOnce(&mut Rules)) -> Result {
        inject::<Organise>().change_rules(self.id, change)
    }

    fn picked(&self, row: Picked) -> Result {
        self.change(|rules| rules.switch(self.part, &row.key))
    }

    fn checked(&self, key: String, _: bool) -> Result {
        self.change(|rules| rules.switch(self.part, &key))
    }

    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "1 to 99")]
    fn at_least(&self, kind: String, count: f64) -> Result {
        self.change(|rules| rules.set_at_least(&kind, count as u32))
    }

    fn all_tags(&self, chosen: usize) -> Result {
        self.change(|rules| rules.ask_all_tags(chosen == 1))
    }

    fn remove(&self) -> Result {
        self.change(|rules| rules.clear(self.part))?;
        sheet::close();
        Ok(())
    }
}

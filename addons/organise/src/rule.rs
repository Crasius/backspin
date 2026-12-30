//! The small dialog of one rule of a collection, under its value in the sentence or under "+ Rule":
//! first the rules that can be added, then the values of the one that was picked, each with its
//! box, and a row that takes the rule away.
//!
//! A click changes the collection at once and the wall behind it follows. The dialog closes when
//! the rule is gone: its last value was taken out, or the last row was clicked.

use backspin::contract::clip::MomentKind;
use backspin::prelude::*;
use backspin::words::inside;

use crate::Organise;
use crate::index::Index;
use crate::rules::{Created, Kept, Rules, SavedAs};
use crate::sentence::{LAST_DAYS, Part, RuleValue};
use crate::tree::Id;

const WIDTH: f32 = 290.0;
/// The most tags and games a list offers: those used most.
const MOST_OFFERED: usize = 10;
/// The rows that are no value. No game, kind or tag has a space in it.
const REMOVE: &str = "remove rule";
const ALL_OR_ANY: &str = "all of them";
/// The place of "All" in that row; "Any" stands behind it.
const ALL_TAGS: u32 = 0;

pub struct EditRule {
    id: Id,
    /// Nothing while it lists the rules to add.
    part: State<Option<Part>>,
}

impl EditRule {
    pub fn new(id: Id, part: Option<Part>) -> Self {
        Self { id, part: State::new(part) }
    }

    fn rules(&self) -> Rules {
        inject::<Organise>().shelf.read(|shelf| {
            let collection = shelf.tree.get(self.id);
            collection.and_then(|collection| collection.rules.clone()).unwrap_or_default()
        })
    }

    fn save(&self, rules: Rules) -> Result {
        inject::<Organise>().change_collections(|tree| tree.set_rules(self.id, rules))
    }

    /// Closes when the rule it shows is gone afterwards.
    fn change_rule(&self, part: Part, change: impl FnOnce(&mut Rules)) -> Result {
        let mut rules = self.rules();
        change(&mut rules);
        self.save(rules)?;
        if !part.is_set(&self.rules()) {
            sheet::close();
        }
        Ok(())
    }

    fn pick(&self, row: Picked) -> Result {
        let Some(part) = self.part.get() else { return self.start_rule(&row.key) };
        if row.key == REMOVE {
            return self.change_rule(part, |rules| part.clear(rules));
        }
        let Some(value) = RuleValue::from_key(part, row.key) else { return Ok(()) };
        self.change_rule(part, |rules| rules.toggle(value))
    }

    /// Starts the rule with its first value, and shows its list.
    fn start_rule(&self, key: &str) -> Result {
        let Some(part) = Part::from_key(key) else { return Ok(()) };
        self.part.set(Some(part));
        let mut rules = self.rules();
        part.start(&mut rules, &inject::<Organise>().index());
        self.save(rules)
    }

    /// The least count of a moment, or whether a clip needs all of the tags.
    fn set_number(&self, row: Set) -> Result {
        let Some(part) = self.part.get() else { return Ok(()) };
        self.change_rule(part, |rules| match part {
            Part::Tags => rules.ask_all_tags(row.value == ALL_TAGS),
            _ => rules.set_at_least(&row.key, row.value),
        })
    }
}

impl Component for EditRule {
    fn view(&self) -> View {
        let rules = self.rules();
        let rows = match self.part.get() {
            None => rows_to_add(&rules),
            Some(part) => rows_of_rule(part, &rules, &inject::<Organise>().index()),
        };
        options(rows).on_pick(Self::pick).on_set(Self::set_number).width(WIDTH).into_view()
    }
}

impl Sheet for EditRule {}

/// The rules that are not there yet.
fn rows_to_add(rules: &Rules) -> Vec<PickRow> {
    let missing = Part::PICKED.into_iter().filter(|part| !part.is_set(rules));
    missing.map(|part| pick_action(part.key(), part.name()).group(t!("rule.edit.add"))).collect()
}

/// The values of a rule under its heading, and the row that takes it away.
fn rows_of_rule(part: Part, rules: &Rules, index: &Index) -> Vec<PickRow> {
    let heading = match part {
        Part::Games => t!("rule.edit.games"),
        Part::Moments => t!("rule.edit.moments"),
        Part::Tags => t!("rule.edit.tags"),
        Part::Favourite => t!("rule.edit.favourites"),
        _ => part.name(),
    };
    let values = value_rows(part, rules, index);
    let mut rows: Vec<PickRow> = values.into_iter().map(|row| row.group(heading)).collect();
    rows.push(pick_action(REMOVE, t!("rule.edit.remove")).danger().icon(Icon::TRASH));
    rows
}

fn value_rows(part: Part, rules: &Rules, index: &Index) -> Vec<PickRow> {
    match part {
        Part::Games => game_rows(rules, index),
        Part::Moments => index.kinds_for_rules().map(|kind| moment_row(kind, rules)).collect(),
        Part::Tags => tag_rows(rules, index),
        Part::SavedAs => SavedAs::ALL
            .map(|saved_as| {
                let is_on = rules.saved_as.contains(&saved_as);
                value_row(&RuleValue::SavedAs(saved_as), saved_as.label(), is_on)
            })
            .into(),
        Part::Favourite => [(true, t!("rule.edit.starred")), (false, t!("rule.edit.not_starred"))]
            .map(|(is_starred, label)| {
                let is_on = rules.favourite == Some(is_starred);
                value_row(&RuleValue::Starred(is_starred), label, is_on)
            })
            .into(),
        Part::Created => LAST_DAYS
            .map(|days| {
                let is_on = rules.created == Some(Created::LastDays(days));
                value_row(&RuleValue::LastDays(days), &t!("rule.edit.last_days", days), is_on)
            })
            .into(),
        Part::Places => Kept::ALL
            .map(|place| {
                let is_on = rules.places.contains(&place);
                value_row(&RuleValue::Place(place), place.label(), is_on)
            })
            .into(),
        Part::Facets | Part::Duration | Part::Title => Vec::new(),
    }
}

fn value_row(value: &RuleValue, label: &str, is_on: bool) -> PickRow {
    pick_row(value.key(), label, is_on)
}

/// The games used most, and those the rule asks for that are not among them.
fn game_rows(rules: &Rules, index: &Index) -> Vec<PickRow> {
    let offered: Vec<&(String, String)> = index.games.iter().take(MOST_OFFERED).collect();
    let is_offered = |game: &String| offered.iter().any(|(id, _)| id == game);
    let others = rules.games.iter().filter(|game| !is_offered(game));

    let row = |id: &String, name: &str| {
        value_row(&RuleValue::Game(id.clone()), name, rules.games.contains(id))
    };
    let offered_rows = offered.iter().map(|(id, name)| row(id, name));
    offered_rows.chain(others.map(|id| row(id, id))).collect()
}

/// A kind of moment, with its least count once the rule asks for it.
fn moment_row(kind: &MomentKind, rules: &Rules) -> PickRow {
    let rule = rules.events.iter().find(|rule| rule.kind == kind.id);
    let row = value_row(&RuleValue::Moment(kind.id.clone()), &kind.one, rule.is_some());
    let Some(rule) = rule else { return row };
    let name = inside(&kind.one);
    let fewer = t!("rule.edit.fewer", kind = &name);
    let more = t!("rule.edit.more", kind = name);
    row.detail(t!("rule.edit.at_least")).count((rule.at_least.max(1), 1), fewer, more)
}

/// The tags used most, those the rule asks for that are not among them, and whether a clip needs
/// all of them.
fn tag_rows(rules: &Rules, index: &Index) -> Vec<PickRow> {
    let asked = rules.asked_tags();
    let offered: Vec<&String> = index.tags.iter().take(MOST_OFFERED).collect();
    let others = asked.iter().filter(|tag| !offered.contains(tag));

    let row = |tag: &String| value_row(&RuleValue::Tag(tag.clone()), tag, asked.contains(tag));
    let mut rows: Vec<PickRow> = offered.iter().copied().chain(others).map(row).collect();
    let choices = [t!("rule.edit.all"), t!("rule.edit.any")];
    let chosen = usize::from(!rules.asks_all_tags());
    rows.push(pick_choice(ALL_OR_ANY, t!("rule.edit.needs"), choices, chosen));
    rows
}

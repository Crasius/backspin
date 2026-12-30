//! The small dialog of one rule of a collection, under its value in the sentence or under "+ Rule":
//! first the rules that can be added, then the values of the one that was picked, each with its
//! box, and a row that takes the rule away.
//!
//! A click changes the collection at once and the wall behind it follows. The dialog closes when
//! the rule is gone: its last value was taken out, or the last row was clicked.

use backspin::prelude::*;
use backspin::words::inside;

use crate::Organise;
use crate::index::Index;
use crate::rules::{Created, Kept, Rules, SavedAs, TagRule};
use crate::sentence::{LAST_DAYS, Part, Switch};
use crate::tree::{Id, Tree};

const WIDTH: f32 = 290.0;
/// The most tags and games a list offers: those used most.
const MOST: usize = 10;
/// The rows that are no value. No game, kind or tag has a space in it.
const REMOVE: &str = "remove rule";
const NEEDS: &str = "all of them";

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
        let organise = inject::<Organise>();
        let of_tree = |tree: &Tree| tree.get(self.id).and_then(|own| own.rules.clone());
        organise.shelf.read(|shelf| of_tree(&shelf.tree)).unwrap_or_default()
    }

    /// Closes when the rule it shows is gone afterwards.
    fn change(&self, part: Part, change: impl FnOnce(&mut Rules)) -> Result {
        let organise = inject::<Organise>();
        let mut rules = self.rules();
        change(&mut rules);
        organise.change(|tree| tree.set_rules(self.id, rules))?;
        if !part.is_set(&self.rules()) {
            sheet::close();
        }
        Ok(())
    }

    fn picked(&self, row: Picked) -> Result {
        let Some(part) = self.part.get() else { return self.start(&row.key) };
        if row.key == REMOVE {
            return self.change(part, |rules| part.clear(rules));
        }
        let Some(value) = Switch::read(part, row.key) else { return Ok(()) };
        self.change(part, |rules| rules.switch(value))
    }

    /// Starts the rule with its first value, and shows its list.
    fn start(&self, key: &str) -> Result {
        let Some(part) = Part::read(key) else { return Ok(()) };
        self.part.set(Some(part));
        let mut rules = self.rules();
        let index = inject::<Organise>().index();
        part.start(&mut rules, &index);
        inject::<Organise>().change(|tree| tree.set_rules(self.id, rules))
    }

    /// The least count of a moment, or whether a clip needs all of the tags.
    fn set(&self, set: Set) -> Result {
        let Some(part) = self.part.get() else { return Ok(()) };
        self.change(part, |rules| match part {
            Part::Tags => rules.ask_all_tags(set.value == 0),
            _ => rules.set_at_least(&set.key, set.value),
        })
    }
}

impl Component for EditRule {
    fn view(&self) -> View {
        let rules = self.rules();
        let rows = match self.part.get() {
            None => adds(&rules),
            Some(part) => {
                let remove = pick_action(REMOVE, t!("rule.edit.remove"));
                let mut rows = values(part, &rules, &inject::<Organise>().index());
                rows.push(remove.danger().icon(Icon::TRASH));
                rows
            }
        };
        options(rows).on_pick(Self::picked).on_set(Self::set).width(WIDTH).into_view()
    }
}

impl Sheet for EditRule {}

/// The rules that are not there yet.
fn adds(rules: &Rules) -> Vec<PickRow> {
    let free = Part::PICKED.into_iter().filter(|part| !part.is_set(rules));
    let row = |part: Part| pick_action(part.key(), part.name()).group(t!("rule.edit.add"));
    free.map(row).collect()
}

fn values(part: Part, rules: &Rules, index: &Index) -> Vec<PickRow> {
    let heading = match part {
        Part::Games => t!("rule.edit.games"),
        Part::Moments => t!("rule.edit.moments"),
        Part::Tags => t!("rule.edit.tags"),
        Part::Favourite => t!("rule.edit.favourites"),
        _ => part.name(),
    };
    let row = |value: Switch, label: String, is_on: bool| {
        pick_row(value.key(), label, is_on).group(heading)
    };
    match part {
        Part::Games => {
            let mut games: Vec<(String, String)> = index.games.iter().take(MOST).cloned().collect();
            let lost = rules.games.iter().filter(|own| !games.iter().any(|(id, _)| id == *own));
            let lost: Vec<_> = lost.map(|own| (own.clone(), own.clone())).collect();
            games.extend(lost);
            let on = |game: &String| rules.games.contains(game);
            games
                .into_iter()
                .map(|(id, name)| {
                    let is_on = on(&id);
                    row(Switch::Game(id), name, is_on)
                })
                .collect()
        }
        Part::Moments => {
            let row = |kind: &backspin::contract::clip::MomentKind| {
                let held = rules.events.iter().find(|own| own.kind == kind.id);
                let row = row(Switch::Moment(kind.id.clone()), kind.one.clone(), held.is_some());
                let Some(held) = held else { return row };
                let name = inside(&kind.one);
                let fewer = t!("rule.edit.fewer", kind = &name);
                let more = t!("rule.edit.more", kind = name);
                row.detail(t!("rule.edit.at_least")).count((held.at_least.max(1), 1), fewer, more)
            };
            index.kinds().map(row).collect()
        }
        Part::Tags => {
            let held = rules.tags.as_ref().map_or(&[][..], TagRule::tags);
            let most = index.tags.iter().take(MOST);
            let mut tags: Vec<&String> = most.collect();
            let lost: Vec<&String> = held.iter().filter(|tag| !tags.contains(tag)).collect();
            tags.extend(lost);
            let mut rows: Vec<PickRow> = tags
                .into_iter()
                .map(|tag| row(Switch::Tag(tag.clone()), tag.clone(), held.contains(tag)))
                .collect();
            let (all, any) = (t!("rule.edit.all"), t!("rule.edit.any"));
            let chosen = usize::from(!rules.asks_all_tags());
            let needs = pick_choice(NEEDS, t!("rule.edit.needs"), [all, any], chosen);
            rows.push(needs.group(heading));
            rows
        }
        Part::SavedAs => SavedAs::ALL
            .map(|own| row(Switch::SavedAs(own), own.label().into(), rules.saved_as.contains(&own)))
            .into(),
        Part::Favourite => [(true, t!("rule.edit.starred")), (false, t!("rule.edit.not_starred"))]
            .map(|(own, label)| {
                row(Switch::Starred(own), label.into(), rules.favourite == Some(own))
            })
            .into(),
        Part::Created => LAST_DAYS
            .map(|days| {
                let is_on = rules.created == Some(Created::LastDays(days));
                row(Switch::LastDays(days), t!("rule.edit.last_days", days), is_on)
            })
            .into(),
        Part::Places => Kept::ALL
            .map(|own| row(Switch::Place(own), own.label().into(), rules.places.contains(&own)))
            .into(),
        Part::Facets | Part::Duration | Part::Title => Vec::new(),
    }
}

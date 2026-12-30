//! [`merge`] and what comes of it (crate doc).

use std::collections::HashMap;

use backspin_contract::group::{DEPTH, Group, Known, Step};
use backspin_contract::limits::budget::{Budget, Over, Share};
use backspin_contract::view::Icon;

use crate::known;

/// What a menu holds at most, and what one add-on may have of it, with the groups its entries are
/// the first in (our own bounds: every line of an open menu is laid out in every frame).
const ALL: Share = Share::new(2_000, 256 << 10);
const MOST: Share = Share::new(500, 64 << 10);

/// One entry an add-on has for the place.
#[derive(Clone, Debug)]
pub struct Own<'a, T> {
    pub addon: &'a str,
    pub addon_name: &'a str,
    pub order: i32,
    pub group: Option<&'a Group>,
    /// It has words for standing without its group's.
    pub can_stand_alone: bool,
    /// What it takes, with all that opens beside it: how many entries, and their words.
    pub size: Share,
    /// How many menus open in each other from it.
    pub levels: usize,
    /// The entry; none for one that is there but has nothing to show now, which still counts for
    /// whether an add-on is alone.
    pub what: Option<T>,
}

/// What stands in a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row<T> {
    /// An entry. `is_alone` says that no word of a group stands over it, so it says all itself.
    One { what: T, is_alone: bool },
    Group {
        /// Its path (`uploads/backups`), which stays whatever its words are.
        key: String,
        word: String,
        icon: Option<Icon>,
        rows: Vec<Self>,
    },
}

/// Something that does not stand, for the add-on's author.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    pub addon: String,
    pub why: String,
}

/// What [`merge`] made.
#[derive(Clone, Debug)]
pub struct Merged<T> {
    parts: Vec<Spot<T>>,
    /// What there still is for whatever comes into it.
    budget: Budget,
    pub left_out: Vec<LeftOut>,
}

/// What stands at the root for one entry or one group.
#[derive(Clone, Debug)]
struct Spot<T> {
    /// The group Backspin knows that it is of.
    known: Option<Known>,
    /// How many menus lie around it.
    level: usize,
    rows: Vec<Row<T>>,
}

/// Where an entry stands, for what comes into its place while it does ([`later`]).
#[derive(Debug)]
pub struct Here<'b> {
    /// No word of a group stands over it.
    pub is_alone: bool,
    level: usize,
    budget: &'b mut Budget,
}

impl<T> Merged<T> {
    /// What stands where Backspin has a place of its own for `known`: the entries of a spot, or the
    /// submenu.
    pub fn take(&mut self, known: Known) -> Vec<Row<T>> {
        let own = self.parts.iter_mut().find(|own| own.known == Some(known));
        own.map(|own| std::mem::take(&mut own.rows)).unwrap_or_default()
    }

    /// The place has a menu of its own for `known`, so its word stands over what is in it, also
    /// where a single add-on has something there.
    pub fn has_word(&mut self, known: Known) {
        for spot in self.parts.iter_mut().filter(|own| own.known == Some(known)) {
            let inside = std::mem::take(&mut spot.rows).into_iter().flat_map(|row| match row {
                Row::Group { rows, .. } => rows,
                Row::One { what, .. } => vec![Row::One { what, is_alone: false }],
            });
            spot.rows = inside.collect();
            spot.level = 1;
        }
    }

    /// All the rest, in order.
    pub fn rest(self) -> Vec<Row<T>> {
        self.parts.into_iter().flat_map(|own| own.rows).collect()
    }

    /// Every entry and where it stands, for what changes in one while it does.
    pub fn each_mut(&mut self, on: &mut impl FnMut(&mut T, &mut Here<'_>)) {
        for spot in &mut self.parts {
            for row in &mut spot.rows {
                row.each_mut((spot.level, &mut self.budget), on);
            }
        }
    }

    /// Where something stands at the root that was put there by itself.
    pub const fn at_the_root(&mut self) -> Here<'_> {
        Here { is_alone: true, level: 0, budget: &mut self.budget }
    }
}

impl<T> Row<T> {
    /// The row with its entries as `to` says them.
    pub fn map<U>(self, to: &impl Fn(T) -> U) -> Row<U> {
        match self {
            Self::One { what, is_alone } => Row::One { what: to(what), is_alone },
            Self::Group { key, word, icon, rows } => {
                let rows = rows.into_iter().map(|row| row.map(to)).collect();
                Row::Group { key, word, icon, rows }
            }
        }
    }

    /// Every entry in it, in order.
    pub fn each(self, on: &mut impl FnMut(T)) {
        match self {
            Self::One { what, .. } => on(what),
            Self::Group { rows, .. } => {
                for row in rows {
                    row.each(on);
                }
            }
        }
    }

    fn each_mut(
        &mut self,
        (level, budget): (usize, &mut Budget),
        on: &mut impl FnMut(&mut T, &mut Here<'_>),
    ) {
        match self {
            Self::One { what, is_alone } => {
                on(what, &mut Here { is_alone: *is_alone, level, budget });
            }
            Self::Group { rows, .. } => {
                for row in rows {
                    row.each_mut((level + 1, &mut *budget), on);
                }
            }
        }
    }
}

/// Merges what add-ons have for a place, in the user's order of them (crate doc).
pub fn merge<'a, T>(all: impl IntoIterator<Item = Own<'a, T>>) -> Merged<T> {
    let all: Vec<Own<'a, T>> = all.into_iter().collect();
    let mut budget = Budget::new(ALL, MOST, all.iter().map(|own| own.addon));
    let (parts, left_out) = within(all, 0, &mut budget);
    Merged { parts, budget, left_out }
}

/// Merges what came for an entry that stands already: several open beside it.
pub fn later<'a, T>(
    all: impl IntoIterator<Item = Own<'a, T>>,
    here: &mut Here<'_>,
) -> (Vec<Row<T>>, Vec<LeftOut>) {
    let all: Vec<Own<'a, T>> = all.into_iter().collect();
    let level = here.level + usize::from(all.len() > 1);
    let (parts, left_out) = within(all, level, here.budget);
    (parts.into_iter().flat_map(|own| own.rows).collect(), left_out)
}

/// Merges `all` into a menu that lies `level` deep, as far as `budget` goes.
fn within<'a, T>(
    mut all: Vec<Own<'a, T>>,
    level: usize,
    budget: &mut Budget,
) -> (Vec<Spot<T>>, Vec<LeftOut>) {
    let mut ranks = HashMap::new();
    for own in &all {
        let next = ranks.len();
        ranks.entry(own.addon).or_insert(next);
    }
    let rank = |own: &Own<'_, T>| ranks.get(own.addon).copied().unwrap_or_default();
    all.sort_by_key(|own| (rank(own), own.order));

    let mut root = Node::default();
    let mut left_out = Vec::new();
    // Each author reads a reason once, for however many entries.
    let mut names_out = |own: &Own<'a, T>, why: String| {
        let line = LeftOut { addon: own.addon.to_owned(), why };
        if !left_out.contains(&line) {
            left_out.push(line);
        }
    };
    let (shown, others): (Vec<_>, Vec<_>) = all.into_iter().partition(|own| own.what.is_some());
    for own in shown {
        let problem = own.group.and_then(Group::problem);
        let path = own.group.filter(|_| problem.is_none()).map_or(&[][..], |group| &group.0);
        if let Some(problem) = problem {
            names_out(&own, problem);
        }
        if level + path.len() + own.levels > DEPTH {
            names_out(
                &own,
                format!("menus open at most {DEPTH} deep, with the groups around them"),
            );
            continue;
        }
        if let Err(over) = budget.take(own.addon, own.size.and(root.adds(path, &own))) {
            names_out(&own, too_much(over));
            continue;
        }
        root.put(path, rank(&own), own);
    }
    for own in others {
        let path = own.group.filter(|group| group.problem().is_none());
        root.count(path.map_or(&[][..], |group| &group.0), rank(&own), &own);
    }
    let spot = |(known, rows)| Spot { known, level, rows };
    (root.parts().into_iter().map(spot).collect(), left_out)
}

fn too_much(over: Over) -> String {
    let (whose, most) = match over {
        Over::Own(most) => ("one add-on", most),
        Over::All(most) => ("all add-ons", most),
    };
    let kilobytes = most.bytes >> 10;
    format!("a menu has at most {} entries and {kilobytes} KB of words of {whose}", most.count)
}

/// Who gave a group its word: the add-on whose key it is before all others, then by the user's
/// order.
type Giver = (bool, usize);

struct Node<'a, T> {
    key: String,
    known: Option<Known>,
    /// The word, and the name of the add-on it is from.
    word: Option<(Giver, &'a str, &'a str)>,
    icon: Option<(Giver, &'a Icon)>,
    /// Every add-on that is in it, whether it shows something now or not.
    addons: Vec<&'a str>,
    parts: Vec<Part<'a, T>>,
    /// Where each group in it stands in `parts`.
    nodes: HashMap<String, usize>,
}

enum Part<'a, T> {
    One { what: T, addon: &'a str, can_stand_alone: bool },
    Node(Node<'a, T>),
}

impl<T> Default for Node<'_, T> {
    fn default() -> Self {
        Self {
            key: String::new(),
            known: None,
            word: None,
            icon: None,
            addons: Vec::new(),
            parts: Vec::new(),
            nodes: HashMap::new(),
        }
    }
}

/// The key of `step` in `own`'s words, beside all others at that spot.
fn key_of<T>(step: &Step, own: &Own<'_, T>) -> String {
    if step.is_own { format!("{}/{}", own.addon, step.key) } else { step.key.clone() }
}

impl<'a, T> Node<'a, T> {
    /// Takes what `own` says of the group at `step`.
    fn hear(&mut self, step: &'a Step, rank: usize, own: &Own<'a, T>) {
        if !self.addons.contains(&own.addon) {
            self.addons.push(own.addon);
        }
        let is_its = step.is_own || step.key.split_once('/').is_some_and(|(of, _)| of == own.addon);
        let giver = (!is_its, rank);
        if !step.word.is_empty() && self.word.is_none_or(|(held, ..)| giver < held) {
            self.word = Some((giver, &step.word, own.addon_name));
        }
        if let Some(icon) = &step.icon
            && self.icon.is_none_or(|(held, _)| giver < held)
        {
            self.icon = Some((giver, icon));
        }
    }

    fn below(&mut self, name: &str) -> Option<&mut Self> {
        match self.parts.get_mut(*self.nodes.get(name)?)? {
            Part::Node(node) => Some(node),
            Part::One { .. } => None,
        }
    }

    /// What `own` brings besides itself: the groups on its `path` that nobody was in before.
    fn adds(&self, path: &[Step], own: &Own<'_, T>) -> Share {
        let Some((step, rest)) = path.split_first() else { return Share::default() };
        let at = self.nodes.get(&key_of(step, own)).and_then(|at| self.parts.get(*at));
        match at {
            Some(Part::Node(node)) => node.adds(rest, own),
            _ => path.iter().map(|own| Share::new(1, own.key.len() + own.word.len())).sum(),
        }
    }

    fn put(&mut self, path: &'a [Step], rank: usize, own: Own<'a, T>) {
        let Some((step, path)) = path.split_first() else {
            let Own { addon, can_stand_alone, what, .. } = own;
            self.parts.extend(what.map(|what| Part::One { what, addon, can_stand_alone }));
            return;
        };
        let name = key_of(step, &own);
        if self.below(&name).is_none() {
            let is_first = self.key.is_empty();
            let known = Known::ALL.into_iter().find(|known| is_first && known.key() == name);
            let key = if is_first { name.clone() } else { format!("{}/{name}", self.key) };
            self.nodes.insert(name.clone(), self.parts.len());
            self.parts.push(Part::Node(Node { key, known, ..Node::default() }));
        }
        if let Some(node) = self.below(&name) {
            node.hear(step, rank, &own);
            node.put(path, rank, own);
        }
    }

    /// Counts an add-on in for the groups of an entry that shows nothing now.
    fn count(&mut self, path: &'a [Step], rank: usize, own: &Own<'a, T>) {
        let Some((step, path)) = path.split_first() else { return };
        if let Some(node) = self.below(&key_of(step, own)) {
            node.hear(step, rank, own);
            node.count(path, rank, own);
        }
    }

    /// Whether its entries stand in its place: nobody else is in it, and each can.
    fn is_lifted(&self) -> bool {
        self.addons.len() == 1
            && self.parts.iter().all(|part| match part {
                Part::One { can_stand_alone, .. } => *can_stand_alone,
                Part::Node(node) => node.is_lifted(),
            })
    }

    /// Whether several add-ons have something in it now.
    fn is_shared(&self) -> bool {
        let mut whose = Vec::new();
        self.whose(&mut whose);
        whose.iter().any(|addon| Some(addon) != whose.first())
    }

    fn whose(&self, all: &mut Vec<&'a str>) {
        for part in &self.parts {
            match part {
                Part::One { addon, .. } => all.push(addon),
                Part::Node(node) => node.whose(all),
            }
        }
    }

    /// The parts of the root, each as it stands in the place itself.
    fn parts(self) -> Vec<(Option<Known>, Vec<Row<T>>)> {
        let mut all = Vec::new();
        let mut of = Vec::new();
        for part in self.parts {
            let (known, rows) = match part {
                Part::Node(node) if node.known.is_some_and(Known::is_spot) && !node.is_shared() => {
                    (node.known, node.inside(true))
                }
                Part::Node(node) => (node.known, node.stand()),
                Part::One { what, .. } => (None, vec![(Row::One { what, is_alone: true }, "")]),
            };
            of.push((known, rows.len()));
            all.extend(rows);
        }
        let mut rows = tell_apart(all).into_iter();
        of.into_iter().map(|(known, count)| (known, rows.by_ref().take(count).collect())).collect()
    }

    /// What stands in its place: itself, or its entries when it is lifted.
    fn stand(self) -> Vec<Given<'a, T>> {
        if self.is_lifted() {
            return self.inside(true);
        }
        let (word, giver) = match (self.known, self.word) {
            (Some(known), _) => (known::word(known).get().to_owned(), ""),
            (None, Some((_, word, giver))) => (word.to_owned(), giver),
            // `Group::problem` lets no group without a word in.
            (None, None) => (self.key.clone(), ""),
        };
        let icon = match self.known {
            Some(known) => Some(known::icon(known)),
            None => self.icon.map(|(_, icon)| icon.clone()),
        };
        let key = self.key.clone();
        vec![(Row::Group { key, word, icon, rows: tell_apart(self.inside(false)) }, giver)]
    }

    fn inside(self, is_alone: bool) -> Vec<Given<'a, T>> {
        let row = |part| match part {
            Part::One { what, .. } => vec![(Row::One { what, is_alone }, "")],
            Part::Node(node) => node.stand(),
        };
        self.parts.into_iter().flat_map(row).collect()
    }
}

/// A row and the name of the add-on its word is from.
type Given<'a, T> = (Row<T>, &'a str);

/// The rows of one spot, where groups that read the same say whose they are.
fn tell_apart<T>(mut all: Vec<Given<'_, T>>) -> Vec<Row<T>> {
    // The first that gives a word, and whether another one gives it too.
    let mut said: HashMap<String, (&str, bool)> = HashMap::new();
    for (row, giver) in &all {
        if let Row::Group { word, .. } = row {
            let (first, is_double) = said.entry(word.to_lowercase()).or_insert((giver, false));
            *is_double |= first != giver;
        }
    }
    for (row, giver) in &mut all {
        if let Row::Group { word, .. } = row
            && said.get(&word.to_lowercase()).is_some_and(|(_, is_double)| *is_double)
            && !giver.is_empty()
        {
            word.push_str(" \u{b7} ");
            word.push_str(giver);
        }
    }
    all.into_iter().map(|(row, _)| row).collect()
}

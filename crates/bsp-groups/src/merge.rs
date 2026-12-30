//! [`merge`] and what comes of it (crate doc).

use std::collections::HashMap;

use backspin_contract::group::{Group, Known, Step};
use backspin_contract::limits::NODES;
use backspin_contract::view::Icon;

use crate::known;

/// One entry an add-on has for the place.
#[derive(Clone, Debug)]
pub struct Own<'a, T> {
    pub addon: &'a str,
    pub addon_name: &'a str,
    pub order: i32,
    pub group: Option<&'a Group>,
    /// It has words for standing without its group's.
    pub can_stand_alone: bool,
    /// How many entries it counts for: itself and those it opens beside it.
    pub size: usize,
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
    /// What stands at the root, with the group Backspin knows that it is of.
    parts: Vec<(Option<Known>, Vec<Row<T>>)>,
    pub left_out: Vec<LeftOut>,
}

impl<T> Merged<T> {
    /// What stands where Backspin has a place of its own for `known`: the entries of a spot, or the
    /// submenu.
    pub fn take(&mut self, known: Known) -> Vec<Row<T>> {
        let own = self.parts.iter_mut().find(|(own, _)| *own == Some(known));
        own.map(|(_, rows)| std::mem::take(rows)).unwrap_or_default()
    }

    /// The place has a menu of its own for `known`, so its word stands over what is in it, also
    /// where a single add-on has something there.
    pub fn has_word(&mut self, known: Known) {
        for (_, rows) in self.parts.iter_mut().filter(|(own, _)| *own == Some(known)) {
            let inside = std::mem::take(rows).into_iter().flat_map(|row| match row {
                Row::Group { rows, .. } => rows,
                Row::One { what, .. } => vec![Row::One { what, is_alone: false }],
            });
            *rows = inside.collect();
        }
    }

    /// All the rest, in order.
    pub fn rest(self) -> Vec<Row<T>> {
        self.parts.into_iter().flat_map(|(_, rows)| rows).collect()
    }

    /// Every entry and whether it stands alone, for what changes in one while it stands.
    pub fn each_mut(&mut self, on: &mut impl FnMut(&mut T, bool)) {
        for row in self.parts.iter_mut().flat_map(|(_, rows)| rows) {
            row.each_mut(on);
        }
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

    fn each_mut(&mut self, on: &mut impl FnMut(&mut T, bool)) {
        match self {
            Self::One { what, is_alone } => on(what, *is_alone),
            Self::Group { rows, .. } => {
                for row in rows {
                    row.each_mut(on);
                }
            }
        }
    }
}

/// Merges what add-ons have for a place, in the user's order of them (crate doc).
pub fn merge<'a, T>(all: impl IntoIterator<Item = Own<'a, T>>) -> Merged<T> {
    let mut all: Vec<Own<'a, T>> = all.into_iter().collect();
    let mut ranks = HashMap::new();
    for own in &all {
        let next = ranks.len();
        ranks.entry(own.addon).or_insert(next);
    }
    let rank = |own: &Own<'_, T>| ranks.get(own.addon).copied().unwrap_or_default();
    all.sort_by_key(|own| (rank(own), own.order));

    let mut root = Node::default();
    let mut left_out = Vec::new();
    let mut count = 0;
    let (shown, others): (Vec<_>, Vec<_>) = all.into_iter().partition(|own| own.what.is_some());
    for own in shown {
        let name_out = |why: String| LeftOut { addon: own.addon.to_owned(), why };
        count += own.size;
        if count > NODES {
            left_out.push(name_out(format!("a menu has at most {NODES} entries of all add-ons")));
            break;
        }
        let problem = own.group.and_then(Group::problem);
        let path = own.group.filter(|_| problem.is_none()).map_or(&[][..], |group| &group.0);
        left_out.extend(problem.map(name_out));
        root.put(path, rank(&own), own);
    }
    for own in others {
        let path = own.group.filter(|group| group.problem().is_none());
        root.count(path.map_or(&[][..], |group| &group.0), rank(&own), &own);
    }
    Merged { parts: root.parts(), left_out }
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
        let key = self.key_below(name);
        self.parts.iter_mut().find_map(|part| match part {
            Part::Node(node) if node.key == key => Some(node),
            _ => None,
        })
    }

    fn key_below(&self, name: &str) -> String {
        if self.key.is_empty() { name.to_owned() } else { format!("{}/{name}", self.key) }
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
            let key = self.key_below(&name);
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
    let said: Vec<_> = all
        .iter()
        .map(|(row, giver)| match row {
            Row::Group { word, .. } => Some((word.to_lowercase(), *giver)),
            Row::One { .. } => None,
        })
        .collect();
    for ((row, giver), own) in all.iter_mut().zip(&said) {
        let Some((own, _)) = own else { continue };
        let is_double = said.iter().flatten().any(|(word, other)| word == own && other != giver);
        if let Row::Group { word, .. } = row
            && is_double
            && !giver.is_empty()
        {
            word.push_str(" \u{b7} ");
            word.push_str(giver);
        }
    }
    all.into_iter().map(|(row, _)| row).collect()
}

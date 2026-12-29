//! The lines of a menu of the wall, a clip's or a heading's, with what a pick of each stands for,
//! and how lines that are alike become one.
//!
//! - **One of a kind stands there by itself, more fold into one line** with the kind's word, which
//!   opens them beside it ([`fold`]). A menu has one level beside it: a line that would open more of
//!   its own there says its words over them instead.
//! - **Lines stand in blocks** with a separator between them. A block of a single line joins its
//!   neighbour ([`joined`]), so no line stands between two separators.
//! - **No icons.** The app's own entries say what they do in a word, and an icon on the add-ons'
//!   alone would set them apart as add-ons; only a check mark says something the word does not.

use egui::{Response, Ui};
use ui_widgets::controls::menu::{self, Entry, Menu};

/// A line of a menu, what a pick of it stands for, and the lines beside it.
pub(in crate::ui) struct Row<'a, A> {
    pub entry: Entry<'a>,
    pub pick: Option<A>,
    pub beside: Vec<(Entry<'a>, Option<A>)>,
}

impl<'a, A> Row<'a, A> {
    pub fn new(entry: Entry<'a>, pick: A) -> Self {
        Self { entry, pick: Some(pick), beside: Vec::new() }
    }

    /// A line that only opens those beside it.
    pub fn opens(entry: Entry<'a>, beside: Vec<(Entry<'a>, Option<A>)>) -> Self {
        Self { entry, pick: None, beside }
    }

    /// The line with its picks as `to` says them.
    pub fn map<B>(self, to: impl Fn(A) -> B) -> Row<'a, B> {
        let beside = self.beside.into_iter().map(|(entry, pick)| (entry, pick.map(&to)));
        Row { entry: self.entry, beside: beside.collect(), pick: self.pick.map(&to) }
    }
}

/// `rows` of one kind (module doc): folded under `word` when they are more than `most`.
pub(in crate::ui) fn fold<'a, A>(
    word: &'a str,
    most: usize,
    rows: Vec<Row<'a, A>>,
) -> Vec<Row<'a, A>> {
    if rows.len() <= most {
        return rows;
    }
    let mut beside = Vec::new();
    let mut was_own = false;
    for row in rows {
        let has_own = !row.beside.is_empty();
        if (has_own || was_own) && !beside.is_empty() {
            beside.push((Entry::Separator, None));
        }
        if has_own {
            if let Entry::Item(item) = row.entry {
                beside.push((Entry::Caption(item.label), None));
            }
            beside.extend(row.beside);
        } else {
            beside.push((row.entry, row.pick));
        }
        was_own = has_own;
    }
    vec![Row::opens(Entry::item(word), beside)]
}

/// `blocks` without those of a single line: it goes to the next block, the last one's to the one
/// before.
pub(in crate::ui) fn joined<'a, A>(
    blocks: impl IntoIterator<Item = Vec<Row<'a, A>>>,
) -> Vec<Vec<Row<'a, A>>> {
    let mut done: Vec<Vec<Row<'a, A>>> = Vec::new();
    let mut waiting = Vec::new();
    for block in blocks {
        waiting.extend(block);
        if waiting.len() > 1 {
            done.push(std::mem::take(&mut waiting));
        }
    }
    match done.last_mut() {
        Some(last) => last.extend(waiting),
        None => done.push(waiting),
    }
    done
}

/// Draws `blocks` as the menu of `owner` while it is open; what was picked.
pub(in crate::ui) fn show<'a, A: Clone>(
    ui: &Ui,
    owner: &Response,
    blocks: impl IntoIterator<Item = Vec<Row<'a, A>>>,
) -> Option<A> {
    let mut rows = Vec::new();
    for block in blocks.into_iter().filter(|block| !block.is_empty()) {
        if !rows.is_empty() {
            rows.push(Row { entry: Entry::Separator, pick: None, beside: Vec::new() });
        }
        rows.extend(block);
    }
    let beside: Vec<Vec<Entry<'a>>> =
        rows.iter().map(|row| row.beside.iter().map(|(entry, _)| *entry).collect()).collect();
    let menus: Vec<Menu<'_>> = beside.iter().map(|entries| Menu::new(entries)).collect();
    let shown = rows.iter().zip(&menus).map(|(row, menu)| {
        if menu.entries.is_empty() { row.entry } else { row.entry.submenu(menu) }
    });
    let shown: Vec<Entry<'_>> = shown.collect();
    let picked = menu::show(ui, owner, &Menu::new(&shown))?;
    let row = rows.get(picked.entry)?;
    match picked.sub {
        Some(sub) => row.beside.get(sub)?.1.clone(),
        None => row.pick.clone(),
    }
}

#[cfg(test)]
mod tests {
    use ui_widgets::controls::menu::Entry;

    use super::{Row, fold, joined};

    fn row(label: &'static str) -> Row<'static, u32> {
        Row::new(Entry::item(label), 1)
    }

    fn label<'a>(entry: &Entry<'a>) -> &'a str {
        match entry {
            Entry::Item(item) => item.label,
            Entry::Caption(words) => words,
            Entry::Separator => "-",
        }
    }

    #[test]
    fn one_of_a_kind_stands_alone_and_more_open_beside_one_line() {
        let one = fold("Share", 1, vec![row("Discord")]);
        assert_eq!((one.len(), label(&one[0].entry)), (1, "Discord"));
        assert!(fold::<u32>("Share", 1, Vec::new()).is_empty());
        let link = Row::opens(Entry::item("Share link"), vec![(Entry::item("Small"), Some(7))]);
        let many = fold("Share", 1, vec![row("Discord"), link, row("Copy file")]);
        assert_eq!((many.len(), label(&many[0].entry)), (1, "Share"));
        let beside: Vec<&str> = many[0].beside.iter().map(|(entry, _)| label(entry)).collect();
        assert_eq!(beside, ["Discord", "-", "Share link", "Small", "-", "Copy file"]);
        assert_eq!(many[0].beside[3].1, Some(7), "with what it stands for");
    }

    #[test]
    fn a_block_of_one_line_joins_its_neighbour() {
        let of = |sizes: &[usize]| -> Vec<usize> {
            let blocks = sizes.iter().map(|size| (0..*size).map(|_| row("a")).collect());
            joined(blocks).iter().map(Vec::len).collect()
        };
        assert_eq!(of(&[3, 3, 2, 2]), [3, 3, 2, 2]);
        assert_eq!(of(&[1, 3, 1, 1]), [4, 2]);
        assert_eq!(of(&[3, 0, 2, 1]), [3, 3]);
        assert_eq!(of(&[0, 1]), [1]);
    }
}

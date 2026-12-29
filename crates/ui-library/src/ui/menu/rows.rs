//! The lines of a menu of the wall, a clip's or a heading's, with what a pick of each stands for,
//! and how lines that are alike become one.
//!
//! - **What several add-ons have of one kind folds into one line** with the kind's word, which
//!   opens them beside it ([`fold`]). A menu has one level beside it: a line that would open more of
//!   its own there says its words over them instead.
//! - **Lines stand in blocks** with a separator between them.
//! - **A line with a pick and others beside it** is picked itself or as one of them
//!   ([`Entry::variants`]).
//! - **No icons.** The app's own entries say what they do in a word, and an icon on the add-ons'
//!   alone would set them apart as add-ons; only a check mark says something the word does not.

use egui::{Response, Ui};
use ui_widgets::controls::menu::{self, Entry, Menu};

/// A line of a menu, what a pick of it stands for, and the lines beside it.
pub(in crate::ui) struct Row<'a, A> {
    pub entry: Entry<'a>,
    pub pick: Option<A>,
    pub beside: Vec<(Entry<'a>, Option<A>)>,
    /// The quiet line under those beside it.
    pub note: Option<&'a str>,
}

impl<'a, A> Row<'a, A> {
    pub fn new(entry: Entry<'a>, pick: A) -> Self {
        Self { entry, pick: Some(pick), beside: Vec::new(), note: None }
    }

    /// A line that only opens those beside it.
    pub fn opens(entry: Entry<'a>, beside: Vec<(Entry<'a>, Option<A>)>) -> Self {
        Self { entry, pick: None, beside, note: None }
    }

    /// The line with its picks as `to` says them.
    pub fn map<B>(self, to: impl Fn(A) -> B) -> Row<'a, B> {
        let beside = self.beside.into_iter().map(|(entry, pick)| (entry, pick.map(&to)));
        let beside = beside.collect();
        Row { entry: self.entry, beside, pick: self.pick.map(&to), note: self.note }
    }
}

/// `rows` of one kind folded under `word` (module doc).
pub(in crate::ui) fn fold<'a, A>(word: &'a str, rows: Vec<Row<'a, A>>) -> Vec<Row<'a, A>> {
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

/// `blocks` with the lines that only open others replaced by those.
pub(in crate::ui) fn unfolded<A: Clone, const N: usize>(
    blocks: [Vec<Row<'_, A>>; N],
) -> [Vec<Row<'_, A>>; N] {
    blocks.map(|block| {
        let lines = block.into_iter().flat_map(|row| match row.pick {
            None if !row.beside.is_empty() => {
                let own = row.beside.into_iter();
                own.map(|(entry, pick)| Row { pick, ..Row::opens(entry, Vec::new()) }).collect()
            }
            _ => vec![row],
        });
        lines.collect()
    })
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
            rows.push(Row::opens(Entry::Separator, Vec::new()));
        }
        rows.extend(block);
    }
    let beside: Vec<Vec<Entry<'a>>> =
        rows.iter().map(|row| row.beside.iter().map(|(entry, _)| *entry).collect()).collect();
    let menus = rows.iter().zip(&beside);
    let menus: Vec<Menu<'_>> =
        menus.map(|(row, entries)| Menu { note: row.note, ..Menu::new(entries) }).collect();
    let shown = rows.iter().zip(&menus).map(|(row, menu)| match row.pick {
        _ if menu.entries.is_empty() => row.entry,
        Some(_) => row.entry.variants(menu),
        None => row.entry.submenu(menu),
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

    use super::{Row, fold};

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
    fn what_is_of_a_kind_opens_beside_one_line() {
        let link = Row::opens(Entry::item("Share link"), vec![(Entry::item("Small"), Some(7))]);
        let many = fold("Share", vec![row("Discord"), link, row("Copy file")]);
        assert_eq!((many.len(), label(&many[0].entry)), (1, "Share"));
        let beside: Vec<&str> = many[0].beside.iter().map(|(entry, _)| label(entry)).collect();
        assert_eq!(beside, ["Discord", "-", "Share link", "Small", "-", "Copy file"]);
        assert_eq!(many[0].beside[3].1, Some(7), "with what it stands for");
    }
}

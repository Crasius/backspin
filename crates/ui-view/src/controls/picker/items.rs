//! Which rows a picker shows for what is typed, under which headings, and what name it would make.

use backspin_contract::view::{Create, PickRow};
use ui_theme::theme::tokens;
use ui_widgets::controls::options::ROW;

/// A heading over rows that stand under a field, and over rows that stand alone.
const HEADING: f32 = 26.0;
const HEADING_ALONE: f32 = 28.0;
const LINE: f32 = 1.0 + 2.0 * tokens::MENU_PAD;
/// A row with choices side by side.
const CHOICES: f32 = 40.0;

/// The parts of a [`backspin_contract::view::Kind::Picker`].
pub(super) struct Own<'d> {
    pub rows: &'d [PickRow],
    pub placeholder: &'d str,
    pub create: Option<&'d Create>,
    pub most: usize,
    pub is_one: bool,
}

impl Own<'_> {
    pub fn has_field(&self) -> bool {
        !self.placeholder.is_empty()
    }
}

/// One part below the field.
pub(super) enum Item<'d> {
    Heading(&'d str),
    Line,
    Row(&'d PickRow),
    Choices(&'d PickRow),
    /// The new name, and what the offer says.
    Create(String, &'d Create),
}

impl Item<'_> {
    pub fn height(&self, has_field: bool) -> f32 {
        match self {
            Self::Heading(_) if has_field => HEADING,
            Self::Heading(_) => HEADING_ALONE,
            Self::Line => LINE,
            Self::Row(_) | Self::Create(..) => ROW,
            Self::Choices(_) => CHOICES,
        }
    }
}

/// The places of the names that fit `typed`, best first; all of them while nothing is typed.
pub(in crate::controls) fn fitting<'n>(
    typed: &str,
    names: impl Iterator<Item = &'n str>,
) -> Vec<usize> {
    let typed = typed.trim().to_lowercase();
    let names: Vec<String> = names.map(str::to_lowercase).collect();
    let mut first: Vec<usize> = Vec::new();
    let mut then = Vec::new();
    for (at, name) in names.iter().enumerate() {
        if name.starts_with(&typed) {
            first.push(at);
        } else if name.contains(&typed) {
            then.push(at);
        }
    }
    first.append(&mut then);
    first
}

/// The name that would be made, when no row has it. Behind a path that is there (`For video /
/// raw`) it is the last part, and only the rows right below that path count. The add-on gets what
/// was typed: it knows the path.
fn new_name<'t>(typed: &'t str, rows: &[PickRow]) -> Option<&'t str> {
    let typed = typed.trim();
    let same = |one: &str, other: &str| one.to_lowercase() == other.to_lowercase();
    let below = typed.rsplit_once('/').and_then(|(path, name)| {
        let mut paths = rows.iter().map(|row| format!("{}{}", row.path, row.label));
        let parent = paths.find(|own| same(own, path.trim()))?;
        Some((format!("{parent} / "), name.trim()))
    });
    let is_held = |row: &PickRow| match &below {
        Some((path, name)) => same(&row.path, path) && same(&row.label, name),
        None => same(&row.label, typed),
    };
    let name = below.as_ref().map_or(typed, |(_, name)| name);
    (!name.is_empty() && !rows.iter().any(is_held)).then_some(name)
}

/// What stands below the field while `typed` is in it.
pub(super) fn items<'d>(own: &Own<'d>, typed: &str) -> Vec<Item<'d>> {
    let is_typing = !typed.trim().is_empty();
    let fitting = fitting(typed, own.rows.iter().map(|row| row.label.as_str()));
    let rows = fitting.iter().filter_map(|at| own.rows.get(*at)).take(own.most);
    let mut items = Vec::new();
    let mut group = "";
    for row in rows {
        if !is_typing && row.group != group {
            items.push(if row.group.is_empty() { Item::Line } else { Item::Heading(&row.group) });
            group = &row.group;
        }
        if !row.choices.is_empty() {
            items.push(Item::Choices(row));
        } else if !row.label.is_empty() {
            items.push(Item::Row(row));
        }
    }
    if let Some((create, name)) = own.create.zip(new_name(typed, own.rows)) {
        if !items.is_empty() {
            items.push(Item::Line);
        }
        items.push(Item::Create(name.to_owned(), create));
    }
    items
}

#[cfg(test)]
mod tests {
    use backspin_contract::view::{Create, PickRow};

    use super::{Item, Own, fitting, items, new_name};

    fn row(path: &str, label: &str, group: &str) -> PickRow {
        let (path, label, group) = (path.into(), label.into(), group.into());
        PickRow { path, label, group, ..PickRow::default() }
    }

    #[test]
    fn rows_that_start_with_the_words_come_first() {
        let names = ["Best aces", "Aces", "Clutches", "Ace of the day"];
        assert_eq!(fitting("ace", names.into_iter()), [1, 3, 0]);
        assert_eq!(fitting("  ", names.into_iter()), [0, 1, 2, 3], "all while nothing is typed");
        assert_eq!(fitting("montage", names.into_iter()), [0_usize; 0]);
    }

    #[test]
    fn only_a_name_no_row_has_can_be_made_and_a_path_counts_below_it() {
        let rows = [row("", "For video", ""), row("For video / ", "Raw", "")];
        assert_eq!(new_name(" Clutches ", &rows), Some("Clutches"));
        assert_eq!(new_name("raw", &rows), None, "its row is above: Enter picks it");
        assert_eq!(new_name("for video / Cuts", &rows), Some("Cuts"));
        assert_eq!(new_name("For video / raw", &rows), None);
        assert_eq!(new_name("Nowhere / Raw", &rows), Some("Nowhere / Raw"));
        assert_eq!(new_name("  ", &rows), None);
    }

    #[test]
    fn groups_stand_under_headings_and_lines_until_the_user_types() {
        let rows = [row("", "Aces", "Recent"), row("", "Clutches", ""), row("", "Smokes", "")];
        let create = Create { label: "Create “{name}”".into(), ..Create::default() };
        let own =
            Own { rows: &rows, placeholder: "Add", create: Some(&create), most: 2, is_one: false };
        let shown = |typed: &str| -> Vec<String> {
            let words = |item: Item<'_>| match item {
                Item::Heading(words) => format!("# {words}"),
                Item::Line => "-".to_owned(),
                Item::Row(row) | Item::Choices(row) => row.label.clone(),
                Item::Create(name, _) => format!("+ {name}"),
            };
            items(&own, typed).into_iter().map(words).collect()
        };
        assert_eq!(shown(""), ["# Recent", "Aces", "-", "Clutches"], "two rows at most");
        assert_eq!(shown("smo"), ["Smokes", "-", "+ smo"], "every row can be found");
        assert_eq!(shown("smokes"), ["Smokes"]);
        assert_eq!(shown("raw"), ["+ raw"]);
    }
}

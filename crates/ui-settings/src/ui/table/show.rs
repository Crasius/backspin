//! Which rows of the table show on a page and which the search finds.

use super::{GROUPS, GroupDef, RowDef, RowId};
use crate::logic::games::is_offered;
use crate::logic::rules;
use crate::page::{Page, SettingsPage, encoder};
use crate::ui::about::pc;
use crate::ui::bind::{moving, places};

/// The groups of `page` the page itself draws (not its per-game ones).
pub(crate) fn groups_of(page: Page) -> impl Iterator<Item = &'static GroupDef> {
    GROUPS.iter().filter(move |group| group.page == page && !group.per_game)
}

/// Whether `group` has a row that shows: one without has no title and no card either.
pub(crate) fn has_rows(page: &SettingsPage, group: &GroupDef) -> bool {
    group.rows.iter().any(|row| shows(page, row))
}

/// Whether `row` shows. The 4:4:4 row shows nowhere unless this GPU records 4:4:4 and plays it back
/// in hardware: what is not offered is not there, greyed or otherwise, and the search does not find
/// it. The places' row shows only while a place can be picked, the move's only while the shell hands
/// one over, a part of this PC only once it is known. On the pages of all games: every other row but "Keep it in", which shows only on an
/// SSD (`crate::drive`), and "Own look for this game". On a game's page: the rows of the fields a game
/// can own and the input overlay, so neither "Keep it in" (a choice per drive), the graphics
/// card (one for every game) nor the rows that set nothing (the game sound, the microphone test).
pub(crate) fn shows(page: &SettingsPage, row: &RowDef) -> bool {
    if row.id == RowId::FullChroma && !encoder::full_chroma_offer(page).any() {
        return false;
    }
    if let RowId::Pc(row) = row.id
        && !pc::is_known(page, row)
    {
        return false;
    }
    if row.id == RowId::Places && !places::any_to_pick(page) {
        return false;
    }
    if row.id == RowId::Move && !moving::is_shown(page) {
        return false;
    }
    match page.scope() {
        Some(_) => row.id.is_overlay() || row.id.game_field().is_some_and(is_offered),
        None => row.id != RowId::OverlayOwn && (row.id != RowId::KeepItIn || page.ssd.is_ssd()),
    }
}

/// Whether the search `query` (trimmed, lower case, not empty) finds `row` of `group`: a row that
/// shows ([`shows`]) whose label, hint, group's title, page's name or other words hold every word
/// of the query, in the language in use or in English. The targets' row is also found by the words of every game's targets, which the
/// games declare (`rules::search_words`).
pub(crate) fn matches(page: &SettingsPage, group: &GroupDef, row: &RowDef, query: &str) -> bool {
    // Storage's and General's own rows are the ones to find.
    if !shows(page, row) || matches!(row.id, RowId::Pc(pc::Pc::Clips | pc::Pc::Start)) {
        return false;
    }
    let mut haystack = row.label.text(page).into_owned();
    let texts = [Some(group.title), Some(group.page.title()), row.also];
    let mut add = |words: &str| {
        haystack.push(' ');
        haystack.push_str(words);
    };
    add(row.label.source());
    for text in texts.into_iter().flatten() {
        add(text.get());
        add(text.source());
    }
    if let Some(hint) = row.hint {
        add(&hint.text(page));
        add(hint.source());
    }
    if row.id == RowId::Targets {
        add(rules::search_words());
    }
    let haystack = haystack.to_lowercase();
    query.split_whitespace().all(|word| haystack.contains(word))
}

/// The query as the search compares it: trimmed and in lower case; `None` when it is empty.
pub(crate) fn normalized(query: &str) -> Option<String> {
    let query = query.trim().to_lowercase();
    (!query.is_empty()).then_some(query)
}

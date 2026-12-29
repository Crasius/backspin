//! The collections' walkthroughs: a shelf of six collections written as the user's file would hold
//! it, twelve clips in and around them, and the page at 1440 by 900 with the rail opened by Ctrl+B
//! (the walkthroughs' world keeps it closed, `support::App::with`).
//!
//! - [`rail`]: Ctrl+B, picking with the switch for sub-collections, create, sub-collection and
//!   rename, reorder and reparent by keyboard and by drag, the refused cycle, clips dropped on a
//!   row, the delete question and the idle frame.
//! - [`quick`]: C on a selection and on a tile, the field that narrows, recent first, the mixed
//!   tick, Create from the typed text, Space and Enter on a row.
//! - [`rules`]: the rule line's values and "+ Rule", the filter's Collection field, Save as
//!   collection and the empty collection's way back.
//! - [`shots`]: every collection state in both themes at 1440 by 900 and the smallest window, and
//!   the layout audit with the rail open.

mod file;
mod quick;
mod rail;
mod rules;
mod shots;

use bsp_model::collection::CollectionId;
use bsp_model::game::GameId;
use bsp_model::time::WallTime;
use bsp_store::AppPaths;
use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use self::file::{ClipFilter, Collections, EventRule};
use crate::support::{self, App, Clip, HeldWrites, NOW_MS, Scratch, settle};

/// The shots' window.
pub const BOARD: Vec2 = vec2(1440.0, 900.0);

/// The shelf's collections:
///
/// ```text
/// Highlights            (clip 11 by hand)
///   Aces                Counter-Strike 2 with a headshot (1 to 4), and clip 5 by hand
///   Clutches            (clips 9 and 10 by hand)
/// For video
///   Raw                 (clip 12 by hand)
/// Funny                 used a minute ago, empty
/// ```
pub struct Shelf {
    pub highlights: CollectionId,
    pub aces: CollectionId,
    pub clutches: CollectionId,
    pub for_video: CollectionId,
    pub raw: CollectionId,
    pub funny: CollectionId,
}

/// Writes the shelf's file and its twelve clips (the [`Shelf`] doc): 1 to 6 and 9 to 12 of
/// Counter-Strike 2, 7 and 8 of THE FINALS.
pub fn write_shelf(paths: &AppPaths) -> Shelf {
    let mut held = Collections::new();
    let highlights = held.create("Highlights", None);
    let aces = held.create("Aces", Some(highlights));
    let rule = ClipFilter {
        games: vec![GameId::new("cs2")],
        events: vec![EventRule { kind: "headshot".to_owned(), at_least: 1 }],
        ..ClipFilter::default()
    };
    held.get_mut(aces).set_filter(rule);
    let clutches = held.create("Clutches", Some(highlights));
    let for_video = held.create("For video", None);
    let raw = held.create("Raw", Some(for_video));
    let funny = held.create("Funny", None);
    held.get_mut(funny).mark_used(WallTime::from_unix_millis(NOW_MS - 60_000));
    held.save(paths);
    let shelf = Shelf { highlights, aces, clutches, for_video, raw, funny };
    for id in 1..=12 {
        let clip = match id {
            1..=4 => Clip::new(id).with(&["headshot"]),
            7 | 8 => Clip::new(id).of("the-finals").with(&["kill"]),
            _ => Clip::new(id).with(&["kill"]),
        };
        let clip = match id {
            5 => clip.in_collection(aces.as_u128()),
            9 | 10 => clip.in_collection(clutches.as_u128()),
            11 => clip.in_collection(highlights.as_u128()),
            12 => clip.in_collection(raw.as_u128()),
            _ => clip,
        };
        clip.write(paths);
    }
    shelf
}

/// The page over the shelf at `size`, settled, the rail opened with Ctrl+B.
pub fn open(scratch: &Scratch, size: Vec2) -> (Harness<'static, App>, Shelf) {
    let shelf = write_shelf(&scratch.paths());
    let mut harness = support::harness(App::organised(scratch, HeldWrites::open()), size);
    settle(&mut harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::B);
    settle(&mut harness);
    (harness, shelf)
}

/// The rail's rows by their spoken names ("Highlights, 8 clips"), top to bottom.
pub fn rail(harness: &Harness<'_, App>) -> Vec<String> {
    harness
        .query_all_by_role(Role::TreeItem)
        .filter_map(|node| node.accesskit_node().label())
        .collect()
}

/// The rail's row of `name`.
pub fn row<'h>(harness: &'h Harness<'_, App>, name: &str) -> egui_kittest::Node<'h> {
    let prefix = format!("{name}, ");
    harness
        .query_all_by_role(Role::TreeItem)
        .find(|node| node.accesskit_node().label().is_some_and(|label| label.starts_with(&prefix)))
        .unwrap_or_else(|| panic!("a row {name}: {:?}", rail(harness)))
}

/// The clips the wall shows, by number, smallest first.
pub fn wall(harness: &Harness<'_, App>) -> Vec<u128> {
    let mut shown: Vec<u128> =
        support::cards(harness).into_iter().map(|(clip, _)| clip.as_u128()).collect();
    shown.sort_unstable();
    shown
}

/// The collection the wall shows.
pub fn picked(harness: &Harness<'_, App>) -> Option<CollectionId> {
    let own = harness.state().library.filter().own.as_ref()?;
    Some(own.key.parse().unwrap())
}

/// Whether the rail stands open, and the collections whose switch is off.
pub fn rail_state(harness: &Harness<'_, App>) -> (bool, Vec<CollectionId>) {
    let (app, name) = (harness.state(), "Alone");
    let without_subs = app.staged.as_ref().and_then(|staged| staged.saved(name));
    (app.library.is_rail_open(), without_subs.unwrap_or_default())
}

/// The collections file as it is on the disk now.
pub fn on_disk(scratch: &Scratch) -> Collections {
    Collections::load(&scratch.paths())
}

/// The collections clip `id` is in by hand, as the page holds it.
pub fn held_by(harness: &Harness<'_, App>, id: u128) -> Vec<CollectionId> {
    support::shown(harness.state(), id).sidecar.collections
}

/// The id of the one collection named `name` on the disk.
pub fn named(collections: &Collections, name: &str) -> CollectionId {
    let mut found = collections.all().iter().filter(|held| held.name() == name);
    let id = found.next().unwrap_or_else(|| panic!("a collection {name}")).id();
    assert!(found.next().is_none(), "one collection {name}");
    id
}

/// The text field that has the keyboard (the rail's rename beside the head's search).
pub fn typing<'h>(harness: &'h Harness<'_, App>) -> egui_kittest::Node<'h> {
    harness
        .query_all_by_role(Role::TextInput)
        .find(egui_kittest::Node::is_focused)
        .unwrap_or_else(|| panic!("a focused text field"))
}

/// Whether the rail's row of `name` is the picked one.
pub fn is_picked(harness: &Harness<'_, App>, name: &str) -> bool {
    row(harness, name).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
}

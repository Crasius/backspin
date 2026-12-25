//! The pages' decisions as pure functions, tested without an egui `Context` (rule `testing`, UI
//! interaction logic): the ranges every control offers and the input it refuses ([`limits`]),
//! the lists of the dropdowns and their words ([`lists`]), hotkey conflicts and names
//! ([`hotkeys`]), the sentences of storage and integrations ([`summary`]), which control a
//! problem belongs to ([`fields`]), the words of each game integration's status
//! ([`integrations`]), the badges under a game's banner ([`integrations::badges`]), the words
//! of a game's match report ([`integrations::report`]), which games the gallery lists
//! ([`games`]), what a change does to the game that runs ([`live`]), the Quality row's entries
//! and an hour of play's size ([`lists::quality`]), what a drag or a key makes of a sharper
//! region ([`regions`]), what stands behind the overlay page's parts ([`backdrop`]) and a game's
//! auto clip rules as its page reads and writes them ([`rules`]), and the Export section's words,
//! choices and list edits with its "What you get" table ([`export`]). `words` holds the parts of a
//! sentence they share.

pub mod backdrop;
pub mod export;
pub mod fields;
pub mod games;
pub mod hotkeys;
pub mod integrations;
pub mod limits;
pub mod lists;
pub mod live;
pub mod regions;
pub mod rules;
pub mod summary;
pub(crate) mod words;

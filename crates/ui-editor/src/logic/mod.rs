//! The stage's decisions as pure functions, tested without an egui context (rule `testing`, UI
//! interaction logic): the frame grid, the start and end points, the moments, the key maps, the
//! times the pages write, the words of the headers and side panels, the plans of the saves, the
//! Export list's entries and sound ([`export::presets`]), what a picked picture may bring
//! ([`picture_file`]) and, for the full-screen player, when its chrome shows and its end card counts
//! down, the words of its feedback pill, the rows of its keys sheet and the picture of its ambient fill.

pub mod ambient;
pub mod chrome;
pub mod export;
pub mod feedback;
pub mod frames;
pub mod keys;
pub mod moments;
pub mod picture_file;
pub mod sheet;
pub mod timecode;
pub mod trim;
pub mod words;

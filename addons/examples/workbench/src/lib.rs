//! Workbench: ten pages, each an example for some words of the kit, a module each.
//! What they remember stands together in [`Workbench`].

mod board;
mod chat;
mod compare;
mod controller;
mod folders;
mod lists;
mod montage;
mod palette;
mod trim;
mod welcome;
mod wheel;

use backspin::prelude::*;

use crate::lists::Selection;

pub struct Workbench {
    // Chat
    chat_messages: State<Vec<chat::ChatMessage>>,
    chat_draft: State<String>,
    chat_shown_profile: State<Option<String>>,
    chat_playing_clip: State<Option<String>>,

    // Colour
    wheel_hue: State<f64>,
    /// Saturation across and darkness down, as the square inside the ring shows them.
    wheel_tone: State<[f64; 2]>,
    wheel_hex: State<String>,
    wheel_preset: State<usize>,

    // Welcome
    welcome_step: State<usize>,
    welcome_profile: State<usize>,
    welcome_is_checking: State<bool>,

    // Compare
    compare_mode: State<usize>,
    compare_zoom: State<f32>,

    // Commands
    palette_query: State<String>,
    palette_last_command: State<Option<&'static str>>,

    // Folders
    folders: State<Vec<folders::Folder>>,
    folders_selection: State<Selection>,
    folders_renaming: State<Option<String>>,
    folders_note: State<Option<String>>,

    // Export board
    board_cards: State<Vec<board::ExportCard>>,
    board_selection: State<Selection>,
    board_is_paused: State<bool>,

    // Trim plan, its times in seconds
    trim_start: State<f32>,
    trim_end: State<f32>,
    trim_playhead: State<f32>,
    trim_zoom: State<f32>,
    trim_snaps: State<bool>,

    // Controller
    controller_picked_button: State<&'static str>,
    controller_assignments: State<Vec<controller::Assignment>>,
    controller_left_stick: State<[f64; 2]>,
    controller_right_stick: State<[f64; 2]>,

    // Montage
    montage_strip: State<Vec<&'static str>>,
    montage_shows_phone_code: State<bool>,
}

impl Default for Workbench {
    fn default() -> Self {
        Self {
            chat_messages: State::new(chat::first_messages()),
            chat_draft: State::default(),
            chat_shown_profile: State::default(),
            chat_playing_clip: State::default(),

            wheel_hue: State::new(217.0),
            wheel_tone: State::new([0.76, 0.035]),
            wheel_hex: State::new("#3B82F6".to_owned()),
            wheel_preset: State::new(0),

            welcome_step: State::new(0),
            welcome_profile: State::new(0),
            welcome_is_checking: State::new(false),

            compare_mode: State::new(0),
            compare_zoom: State::new(1.0),

            palette_query: State::default(),
            palette_last_command: State::default(),

            folders: State::new(folders::first_folders()),
            folders_selection: State::new(Selection::only("highlights")),
            folders_renaming: State::default(),
            folders_note: State::default(),

            board_cards: State::new(board::first_cards()),
            board_selection: State::default(),
            board_is_paused: State::new(false),

            trim_start: State::new(10.0),
            trim_end: State::new(44.0),
            trim_playhead: State::new(22.0),
            trim_zoom: State::new(1.0),
            trim_snaps: State::new(true),

            controller_picked_button: State::new("a"),
            controller_assignments: State::new(controller::first_assignments()),
            controller_left_stick: State::new([0.0, 0.0]),
            controller_right_stick: State::new([0.0, 0.0]),

            montage_strip: State::new(montage::first_strip()),
            montage_shows_phone_code: State::new(false),
        }
    }
}

impl Addon for Workbench {
    fn setup(app: &mut Setup<Self>) {
        app.page("chat", "Chat", Self::chat_page).icon(Icon::USERS);
        app.page("wheel", "Colour", Self::wheel_page).icon(Icon::PALETTE);
        app.page("welcome", "Welcome", Self::welcome_page).icon(Icon::STAR);
        app.page("compare", "Compare", Self::compare_page).icon(Icon::IMAGE);
        app.page("palette", "Commands", Self::palette_page).icon(Icon::MAGNIFYING_GLASS);
        app.page("folders", "Folders", Self::folders_page).icon(Icon::FOLDER_OPEN);
        app.page("board", "Export board", Self::board_page).icon(Icon::EXPORT);
        app.page("trim", "Trim plan", Self::trim_page).icon(Icon::SCISSORS);
        app.page("controller", "Controller", Self::controller_page).icon(Icon::GAME_CONTROLLER);
        app.page("montage", "Montage", Self::montage_page).icon(Icon::FILM_STRIP);
    }
}

/// What stands at the top of a page: its name and what to try there.
fn page_intro(name: &str, hint: &str) -> View {
    column((title(name), small(hint).muted())).gap(2.0)
}

backspin::export!(Workbench);

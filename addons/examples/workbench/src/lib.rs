//! Workbench: ten UI features exercising the Backspin declarative kit.

mod board;
mod chat;
mod compare;
mod controller;
mod folders;
mod montage;
mod palette;
mod trim;
mod welcome;
mod wheel;

use backspin::prelude::*;

pub struct Workbench {
    // 1. Chat
    chat_messages: State<Vec<chat::ChatMessage>>,
    chat_draft: State<String>,
    chat_mention: State<Option<String>>,
    chat_opened_clip: State<Option<String>>,

    // 2. Colour wheel
    wheel_hue: State<f64>,
    wheel_sv: State<[f64; 2]>,
    wheel_hex: State<String>,
    wheel_preset: State<usize>,

    // 3. Welcome card
    welcome_step: State<usize>,
    welcome_preset: State<usize>,
    welcome_waiting: State<bool>,

    // 4. Compare
    compare_mode: State<usize>,
    compare_zoom: State<f64>,

    // 5. Command palette
    palette_query: State<String>,
    palette_active: State<usize>,
    palette_ran: State<Option<String>>,

    // 6. Folder tree
    folders: State<Vec<folders::Folder>>,
    folders_picked: State<Vec<String>>,
    folders_anchor: State<Option<String>>,
    folders_renaming: State<Option<String>>,
    folders_status: State<Option<String>>,

    // 7. Export board (queue + columns)
    board_cards: State<Vec<board::ExportCard>>,
    board_picked: State<Vec<String>>,
    board_anchor: State<Option<String>>,
    board_paused: State<bool>,

    // 8. Trim plan
    trim_start: State<f64>,
    trim_end: State<f64>,
    trim_playhead: State<f64>,
    trim_zoom: State<f64>,
    trim_snap: State<bool>,

    // 9. Controller
    ctrl_picked: State<String>,
    ctrl_map: State<Vec<(String, String)>>,
    ctrl_left: State<[f64; 2]>,
    ctrl_right: State<[f64; 2]>,

    // 10. Montage builder
    montage_strip: State<Vec<&'static str>>,
    montage_qr_open: State<bool>,
}

impl Default for Workbench {
    fn default() -> Self {
        Self {
            chat_messages: State::new(chat::initial_messages()),
            chat_draft: State::new(String::new()),
            chat_mention: State::new(None),
            chat_opened_clip: State::new(None),

            wheel_hue: State::new(217.0),
            wheel_sv: State::new([0.76, 0.035]),
            wheel_hex: State::new("#3B82F6".into()),
            wheel_preset: State::new(0),

            welcome_step: State::new(0),
            welcome_preset: State::new(0),
            welcome_waiting: State::new(false),

            compare_mode: State::new(0),
            compare_zoom: State::new(1.0),

            palette_query: State::new(String::new()),
            palette_active: State::new(0),
            palette_ran: State::new(None),

            folders: State::new(folders::initial_folders()),
            folders_picked: State::new(vec!["highlights".into()]),
            folders_anchor: State::new(Some("highlights".into())),
            folders_renaming: State::new(None),
            folders_status: State::new(None),

            board_cards: State::new(board::initial_board()),
            board_picked: State::new(Vec::new()),
            board_anchor: State::new(None),
            board_paused: State::new(false),

            trim_start: State::new(10.0),
            trim_end: State::new(44.0),
            trim_playhead: State::new(22.0),
            trim_zoom: State::new(1.0),
            trim_snap: State::new(true),

            ctrl_picked: State::new("a".into()),
            ctrl_map: State::new(vec![
                ("a".into(), "Save clip".into()),
                ("lb".into(), "Toggle mic".into()),
            ]),
            ctrl_left: State::new([0.0, 0.0]),
            ctrl_right: State::new([0.0, 0.0]),

            montage_strip: State::new(montage::initial_strip()),
            montage_qr_open: State::new(false),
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

backspin::export!(Workbench);

//! The app's icons, by name; `assets/ui-icons` holds the drawings.

use std::borrow::Cow;

use crate::view::Icon;

impl Icon {
    pub const ARROW_CLOCKWISE: Self = Self(Cow::Borrowed("arrow_clockwise"));
    pub const ARROW_COUNTER_CLOCKWISE: Self = Self(Cow::Borrowed("arrow_counter_clockwise"));
    pub const ARROW_DOWN: Self = Self(Cow::Borrowed("arrow_down"));
    pub const ARROW_LEFT: Self = Self(Cow::Borrowed("arrow_left"));
    pub const ARROW_LINE_LEFT: Self = Self(Cow::Borrowed("arrow_line_left"));
    pub const ARROW_LINE_RIGHT: Self = Self(Cow::Borrowed("arrow_line_right"));
    pub const ARROW_RIGHT: Self = Self(Cow::Borrowed("arrow_right"));
    pub const ARROW_SQUARE_OUT: Self = Self(Cow::Borrowed("arrow_square_out"));
    pub const ARROW_UP: Self = Self(Cow::Borrowed("arrow_up"));
    pub const BOOKMARK_SIMPLE: Self = Self(Cow::Borrowed("bookmark_simple"));
    pub const BROADCAST: Self = Self(Cow::Borrowed("broadcast"));
    pub const CARET_DOWN: Self = Self(Cow::Borrowed("caret_down"));
    pub const CARET_LEFT: Self = Self(Cow::Borrowed("caret_left"));
    pub const CARET_LINE_LEFT: Self = Self(Cow::Borrowed("caret_line_left"));
    pub const CARET_LINE_RIGHT: Self = Self(Cow::Borrowed("caret_line_right"));
    pub const CARET_RIGHT: Self = Self(Cow::Borrowed("caret_right"));
    pub const CARET_UP: Self = Self(Cow::Borrowed("caret_up"));
    pub const CHECK: Self = Self(Cow::Borrowed("check"));
    pub const CHECK_CIRCLE: Self = Self(Cow::Borrowed("check_circle"));
    pub const CHECK_SQUARE: Self = Self(Cow::Borrowed("check_square"));
    pub const CIRCLE: Self = Self(Cow::Borrowed("circle"));
    pub const CIRCLE_NOTCH: Self = Self(Cow::Borrowed("circle_notch"));
    pub const CLOCK: Self = Self(Cow::Borrowed("clock"));
    pub const CLOCK_COUNTER_CLOCKWISE: Self = Self(Cow::Borrowed("clock_counter_clockwise"));
    pub const CLOUD: Self = Self(Cow::Borrowed("cloud"));
    pub const COFFEE: Self = Self(Cow::Borrowed("coffee"));
    pub const COPY: Self = Self(Cow::Borrowed("copy"));
    pub const CORNERS_IN: Self = Self(Cow::Borrowed("corners_in"));
    pub const CORNERS_OUT: Self = Self(Cow::Borrowed("corners_out"));
    pub const CPU: Self = Self(Cow::Borrowed("cpu"));
    pub const CROSSHAIR: Self = Self(Cow::Borrowed("crosshair"));
    pub const DOTS_THREE: Self = Self(Cow::Borrowed("dots_three"));
    pub const DOTS_THREE_VERTICAL: Self = Self(Cow::Borrowed("dots_three_vertical"));
    pub const EXPORT: Self = Self(Cow::Borrowed("export"));
    pub const EYE: Self = Self(Cow::Borrowed("eye"));
    pub const EYE_SLASH: Self = Self(Cow::Borrowed("eye_slash"));
    pub const FAST_FORWARD: Self = Self(Cow::Borrowed("fast_forward"));
    pub const FILE_VIDEO: Self = Self(Cow::Borrowed("file_video"));
    pub const FILM_STRIP: Self = Self(Cow::Borrowed("film_strip"));
    pub const FIRE: Self = Self(Cow::Borrowed("fire"));
    pub const FIRST_AID: Self = Self(Cow::Borrowed("first_aid"));
    pub const FLOPPY_DISK: Self = Self(Cow::Borrowed("floppy_disk"));
    pub const FOLDER_OPEN: Self = Self(Cow::Borrowed("folder_open"));
    pub const FOLDER_SIMPLE: Self = Self(Cow::Borrowed("folder_simple"));
    pub const FUNNEL_SIMPLE: Self = Self(Cow::Borrowed("funnel_simple"));
    pub const GAME_CONTROLLER: Self = Self(Cow::Borrowed("game_controller"));
    pub const GAUGE: Self = Self(Cow::Borrowed("gauge"));
    pub const GEAR: Self = Self(Cow::Borrowed("gear"));
    pub const GLOBE: Self = Self(Cow::Borrowed("globe"));
    pub const GRAPHICS_CARD: Self = Self(Cow::Borrowed("graphics_card"));
    pub const HANDSHAKE: Self = Self(Cow::Borrowed("handshake"));
    pub const HARD_DRIVES: Self = Self(Cow::Borrowed("hard_drives"));
    pub const HEADPHONES: Self = Self(Cow::Borrowed("headphones"));
    pub const IMAGE: Self = Self(Cow::Borrowed("image"));
    pub const INFO: Self = Self(Cow::Borrowed("info"));
    pub const KEYBOARD: Self = Self(Cow::Borrowed("keyboard"));
    pub const LIGHTNING: Self = Self(Cow::Borrowed("lightning"));
    pub const LINK_SIMPLE: Self = Self(Cow::Borrowed("link_simple"));
    pub const MAGNIFYING_GLASS: Self = Self(Cow::Borrowed("magnifying_glass"));
    pub const MICROPHONE: Self = Self(Cow::Borrowed("microphone"));
    pub const MICROPHONE_SLASH: Self = Self(Cow::Borrowed("microphone_slash"));
    pub const MINUS: Self = Self(Cow::Borrowed("minus"));
    pub const MINUS_SQUARE: Self = Self(Cow::Borrowed("minus_square"));
    pub const MOMENTS: Self = Self(Cow::Borrowed("moments"));
    pub const MONITOR: Self = Self(Cow::Borrowed("monitor"));
    pub const MOUSE: Self = Self(Cow::Borrowed("mouse"));
    pub const MUSIC_NOTE: Self = Self(Cow::Borrowed("music_note"));
    pub const PALETTE: Self = Self(Cow::Borrowed("palette"));
    pub const PAUSE: Self = Self(Cow::Borrowed("pause"));
    pub const PENCIL_SIMPLE: Self = Self(Cow::Borrowed("pencil_simple"));
    pub const PLAY: Self = Self(Cow::Borrowed("play"));
    pub const PLUS: Self = Self(Cow::Borrowed("plus"));
    pub const PROHIBIT: Self = Self(Cow::Borrowed("prohibit"));
    pub const RECORD: Self = Self(Cow::Borrowed("record"));
    pub const REPEAT: Self = Self(Cow::Borrowed("repeat"));
    pub const REPLAY: Self = Self(Cow::Borrowed("replay"));
    pub const REWIND: Self = Self(Cow::Borrowed("rewind"));
    pub const SCISSORS: Self = Self(Cow::Borrowed("scissors"));
    pub const SIDEBAR_SIMPLE: Self = Self(Cow::Borrowed("sidebar_simple"));
    pub const SKIP_BACK: Self = Self(Cow::Borrowed("skip_back"));
    pub const SKIP_FORWARD: Self = Self(Cow::Borrowed("skip_forward"));
    pub const SKULL: Self = Self(Cow::Borrowed("skull"));
    pub const SLIDERS_HORIZONTAL: Self = Self(Cow::Borrowed("sliders_horizontal"));
    pub const SPEAKER_HIGH: Self = Self(Cow::Borrowed("speaker_high"));
    pub const SPEAKER_SIMPLE_HIGH: Self = Self(Cow::Borrowed("speaker_simple_high"));
    pub const SPEAKER_SIMPLE_X: Self = Self(Cow::Borrowed("speaker_simple_x"));
    pub const SPEAKER_X: Self = Self(Cow::Borrowed("speaker_x"));
    pub const SQUARE: Self = Self(Cow::Borrowed("square"));
    pub const STACK: Self = Self(Cow::Borrowed("stack"));
    pub const STAR: Self = Self(Cow::Borrowed("star"));
    pub const STAR_FILL: Self = Self(Cow::Borrowed("star_fill"));
    pub const STOP: Self = Self(Cow::Borrowed("stop"));
    pub const TAG: Self = Self(Cow::Borrowed("tag"));
    pub const TARGET: Self = Self(Cow::Borrowed("target"));
    pub const TRASH: Self = Self(Cow::Borrowed("trash"));
    pub const TROPHY: Self = Self(Cow::Borrowed("trophy"));
    pub const USERS: Self = Self(Cow::Borrowed("users"));
    pub const WARNING: Self = Self(Cow::Borrowed("warning"));
    pub const WARNING_CIRCLE: Self = Self(Cow::Borrowed("warning_circle"));
    pub const X: Self = Self(Cow::Borrowed("x"));
    pub const X_CIRCLE: Self = Self(Cow::Borrowed("x_circle"));
}

/// Every icon there is.
pub const ALL: &[Icon] = &[
    Icon::ARROW_CLOCKWISE,
    Icon::ARROW_COUNTER_CLOCKWISE,
    Icon::ARROW_DOWN,
    Icon::ARROW_LEFT,
    Icon::ARROW_LINE_LEFT,
    Icon::ARROW_LINE_RIGHT,
    Icon::ARROW_RIGHT,
    Icon::ARROW_SQUARE_OUT,
    Icon::ARROW_UP,
    Icon::BOOKMARK_SIMPLE,
    Icon::BROADCAST,
    Icon::CARET_DOWN,
    Icon::CARET_LEFT,
    Icon::CARET_LINE_LEFT,
    Icon::CARET_LINE_RIGHT,
    Icon::CARET_RIGHT,
    Icon::CARET_UP,
    Icon::CHECK,
    Icon::CHECK_CIRCLE,
    Icon::CHECK_SQUARE,
    Icon::CIRCLE,
    Icon::CIRCLE_NOTCH,
    Icon::CLOCK,
    Icon::CLOCK_COUNTER_CLOCKWISE,
    Icon::CLOUD,
    Icon::COFFEE,
    Icon::COPY,
    Icon::CORNERS_IN,
    Icon::CORNERS_OUT,
    Icon::CPU,
    Icon::CROSSHAIR,
    Icon::DOTS_THREE,
    Icon::DOTS_THREE_VERTICAL,
    Icon::EXPORT,
    Icon::EYE,
    Icon::EYE_SLASH,
    Icon::FAST_FORWARD,
    Icon::FILE_VIDEO,
    Icon::FILM_STRIP,
    Icon::FIRE,
    Icon::FIRST_AID,
    Icon::FLOPPY_DISK,
    Icon::FOLDER_OPEN,
    Icon::FOLDER_SIMPLE,
    Icon::FUNNEL_SIMPLE,
    Icon::GAME_CONTROLLER,
    Icon::GAUGE,
    Icon::GEAR,
    Icon::GLOBE,
    Icon::GRAPHICS_CARD,
    Icon::HANDSHAKE,
    Icon::HARD_DRIVES,
    Icon::HEADPHONES,
    Icon::IMAGE,
    Icon::INFO,
    Icon::KEYBOARD,
    Icon::LIGHTNING,
    Icon::LINK_SIMPLE,
    Icon::MAGNIFYING_GLASS,
    Icon::MICROPHONE,
    Icon::MICROPHONE_SLASH,
    Icon::MINUS,
    Icon::MINUS_SQUARE,
    Icon::MOMENTS,
    Icon::MONITOR,
    Icon::MOUSE,
    Icon::MUSIC_NOTE,
    Icon::PALETTE,
    Icon::PAUSE,
    Icon::PENCIL_SIMPLE,
    Icon::PLAY,
    Icon::PLUS,
    Icon::PROHIBIT,
    Icon::RECORD,
    Icon::REPEAT,
    Icon::REPLAY,
    Icon::REWIND,
    Icon::SCISSORS,
    Icon::SIDEBAR_SIMPLE,
    Icon::SKIP_BACK,
    Icon::SKIP_FORWARD,
    Icon::SKULL,
    Icon::SLIDERS_HORIZONTAL,
    Icon::SPEAKER_HIGH,
    Icon::SPEAKER_SIMPLE_HIGH,
    Icon::SPEAKER_SIMPLE_X,
    Icon::SPEAKER_X,
    Icon::SQUARE,
    Icon::STACK,
    Icon::STAR,
    Icon::STAR_FILL,
    Icon::STOP,
    Icon::TAG,
    Icon::TARGET,
    Icon::TRASH,
    Icon::TROPHY,
    Icon::USERS,
    Icon::WARNING,
    Icon::WARNING_CIRCLE,
    Icon::X,
    Icon::X_CIRCLE,
];

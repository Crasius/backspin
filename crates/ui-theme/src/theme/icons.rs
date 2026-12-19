//! The app's own icon set: which icons exist, what each stands for, which icon stands for which
//! action, and [`paint`], which draws one tinted in the caller's colour.
//!
//! # The drawings
//!
//! Every icon is an original drawing in one style, solid glyphs: a filled silhouette on a 24 by
//! 24 grid, 3 px strokes where a shape is a line, details as negative cut-outs, one colour, compact
//! and bold, made to read at 16 px. The sources are the SVG files in `assets/ui-icons/` (white
//! fill, 24 by 24 view box), drawn by `assets/ui-icons/build.py`; the table below embeds each file
//! at build time. A new icon is a new entry in the script and a new row in the table. The drawings
//! sit centred on their grid, so an icon is centred on its slot by construction (UL-16).
//!
//! # Rendering
//!
//! [`paint`] draws an icon as one textured rectangle on the physical pixel grid, so it is crisp
//! at every size and display scale. The texture is the icon rasterised by resvg at exactly the
//! pixel size it is drawn at (module `raster`), coverage only (white with alpha), and the caller's
//! colour tints it. Each size and scale is rasterised once and kept in the context's memory; the
//! steady path is a map lookup and a reference count, no allocation of its own and no
//! rasterising per frame.
//!
//! # States
//!
//! One weight for every size and both palettes. An icon whose toggle shows its state through its
//! drawing has a filled twin ([`Icon::lit`]): the outlined star and the filled one.
//!
//! # Action map
//!
//! One icon per action across the app ([`Action`]), and no icon for two actions; the shortcut shows
//! in the tooltip as "Label (Key)" ([`Action::tooltip`]).
//!
//! | Action | Icon | Shortcut |
//! |---|---|---|
//! | Play / Pause | `PLAY` / `PAUSE` | Space |
//! | Previous / next frame | `CARET_LINE_LEFT` / `CARET_LINE_RIGHT` | , / . |
//! | Back / forward five seconds | `REWIND` / `FAST_FORWARD` | Shift+Left / Shift+Right |
//! | Previous / next clip | `CARET_LEFT` / `CARET_RIGHT` | Left / Right |
//! | Previous / next moment | `SKIP_BACK` / `SKIP_FORWARD` | J / L |
//! | Set start / end | `ARROW_LINE_LEFT` / `ARROW_LINE_RIGHT` | I / O |
//! | Trim | `SCISSORS` | |
//! | Export | `EXPORT` | Enter |
//! | Delete clip | `TRASH` | Delete |
//! | Rename | `PENCIL_SIMPLE` | F2 |
//! | Bookmark | `BOOKMARK_SIMPLE` | |
//! | Save clip | `FLOPPY_DISK` | |
//! | Start / stop recording | `RECORD` / `STOP` | |
//! | Replay buffer | `CLOCK_COUNTER_CLOCKWISE` | |
//! | Mute / unmute | `SPEAKER_HIGH` / `SPEAKER_X` | M |
//! | Full screen / leave it | `CORNERS_OUT` / `CORNERS_IN` | Esc to leave |
//! | Back / forward (navigation) | `ARROW_LEFT` / `ARROW_RIGHT` | Alt+Left / Alt+Right |
//! | Retry, refresh | `ARROW_CLOCKWISE` | F5 |
//! | Reset to default | `ARROW_COUNTER_CLOCKWISE` | |
//! | Copy file | `COPY` | Ctrl+C |
//! | Copy path | `LINK_SIMPLE` | |
//! | Show in folder | `FOLDER_SIMPLE` | |
//! | File details | `INFO` | I |
//! | More actions | `DOTS_THREE` | Shift+F10 |
//! | Settings | `GEAR` | Ctrl+, |
//! | Search | `MAGNIFYING_GLASS` | Ctrl+F |
//! | Filter | `FUNNEL_SIMPLE` | |
//! | Favourite | `STAR` (`STAR_FILL` when set) | F |
//! | Close, dismiss, cancel, clear | `X` | Esc |
//! | Replay (a clip that ended) | `REPLAY` | Space |
//! | Loop the kept part | `REPEAT` | |
//! | Moments (the full-screen list) | `MOMENTS` | |
//! | Keys (the sheet of every key) | `KEYBOARD` | ? |

mod raster;

pub use raster::paint;

/// A dropdown's chevron.
pub const SIZE_SMALL: f32 = super::tokens::ICON_SMALL;
/// Back links, the pager, the details' close.
pub const SIZE: f32 = super::tokens::ICON;
/// The gear, the head's back button and the transport.
pub const SIZE_LARGE: f32 = super::tokens::ICON_LARGE;

/// One icon of the set; the constants below name them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Icon(u8);

impl Icon {
    /// The icon's file name in `assets/ui-icons/`, without `.svg`.
    pub fn name(self) -> &'static str {
        SOURCES[usize::from(self.0)].0
    }

    /// The icon's SVG source.
    fn svg(self) -> &'static [u8] {
        SOURCES[usize::from(self.0)].1
    }

    /// The icon whose file is `name`: how an add-on's manifest names an icon of the set
    /// (`bsp_addon::manifest::ViewKind::Page`). `None` for a name the set does not hold.
    pub fn named(name: &str) -> Option<Self> {
        ALL.iter().copied().find(|icon| icon.name() == name)
    }

    /// The icon that shows a toggle of this icon switched on: its filled twin where it has one
    /// (module doc, States), else itself.
    #[must_use]
    pub const fn lit(self, is_on: bool) -> Self {
        if is_on && self.0 == STAR.0 { STAR_FILL } else { self }
    }
}

/// The table: each icon's constant, its file and what it stands for. One macro keeps the three in
/// one row, and gives every icon its own drawing test.
macro_rules! icon_set {
    ($($name:ident = $file:literal, $meaning:literal;)*) => {
        mod index {
            #[expect(
                non_camel_case_types,
                clippy::upper_case_acronyms,
                reason = "the variants are the icons' constant names"
            )]
            #[derive(Clone, Copy)]
            pub(super) enum Index { $($name,)* }
        }

        $(
            #[doc = $meaning]
            pub const $name: Icon = Icon(index::Index::$name as u8);
        )*

        /// Every icon, in the table's order.
        pub const ALL: [Icon; [$($file),*].len()] = [$($name),*];

        /// Each icon's file name and SVG source, by its index.
        const SOURCES: [(&str, &[u8]); ALL.len()] = [$(
            ($file, include_bytes!(concat!("../../../../assets/ui-icons/", $file, ".svg"))),
        )*];

        /// One test per icon: drawn at 16 px, inside its box.
        #[cfg(test)]
        mod drawn {
            $(
                #[test]
                #[expect(non_snake_case, reason = "each test carries its icon's constant name")]
                fn $name() {
                    super::raster::tests::assert_drawn(super::$name);
                }
            )*
        }
    };
}

icon_set! {
    ARROW_CLOCKWISE = "arrow_clockwise", "Retry, refresh: an open circle turning clockwise.";
    ARROW_COUNTER_CLOCKWISE = "arrow_counter_clockwise", "Reset to default: the circle turning back.";
    ARROW_DOWN = "arrow_down", "The down arrow key.";
    ARROW_LEFT = "arrow_left", "Navigate back; the left arrow key.";
    ARROW_LINE_LEFT = "arrow_line_left", "Set the trim's start: an arrow against a bar.";
    ARROW_LINE_RIGHT = "arrow_line_right", "Set the trim's end.";
    ARROW_RIGHT = "arrow_right", "Navigate forward; the right arrow key.";
    ARROW_SQUARE_OUT = "arrow_square_out", "Open outside the app.";
    ARROW_UP = "arrow_up", "The up arrow key.";
    BOOKMARK_SIMPLE = "bookmark_simple", "Bookmark a moment.";
    BROADCAST = "broadcast", "Live: a dot sending waves.";
    CARET_DOWN = "caret_down", "A dropdown's chevron.";
    CARET_LEFT = "caret_left", "Previous clip, back links, the pager.";
    CARET_LINE_LEFT = "caret_line_left", "Previous frame: a chevron against a bar.";
    CARET_LINE_RIGHT = "caret_line_right", "Next frame.";
    CARET_RIGHT = "caret_right", "Next clip, a row that opens a page.";
    CARET_UP = "caret_up", "Back to the top.";
    CHECK = "check", "Done, chosen, copied.";
    CHECK_CIRCLE = "check_circle", "Success.";
    CHECK_SQUARE = "check_square", "A ticked box.";
    CIRCLE = "circle", "An empty ring: not chosen.";
    CIRCLE_NOTCH = "circle_notch", "Busy, standing still.";
    CLOCK = "clock", "A time.";
    CLOCK_COUNTER_CLOCKWISE = "clock_counter_clockwise", "The replay buffer: a clock turning back.";
    CLOUD = "cloud", "Cloud storage: a place clips go to beside this PC.";
    COFFEE = "coffee", "Support Backspin: a cup on its saucer, steaming.";
    COPY = "copy", "Copy: two squares.";
    CORNERS_IN = "corners_in", "Leave full screen.";
    CORNERS_OUT = "corners_out", "Full screen.";
    CPU = "cpu", "The processor.";
    CROSSHAIR = "crosshair", "Aim, a shot.";
    DOTS_THREE = "dots_three", "More actions.";
    DOTS_THREE_VERTICAL = "dots_three_vertical", "More actions in a narrow column.";
    EXPORT = "export", "Export: an arrow out of a tray.";
    EYE = "eye", "Show.";
    EYE_SLASH = "eye_slash", "Hide.";
    FAST_FORWARD = "fast_forward", "Forward five seconds.";
    FILE_VIDEO = "file_video", "A video file.";
    FILM_STRIP = "film_strip", "Clips.";
    FIRE = "fire", "A streak.";
    FIRST_AID = "first_aid", "Healing.";
    FLOPPY_DISK = "floppy_disk", "Save a clip.";
    FOLDER_OPEN = "folder_open", "Open a folder.";
    FOLDER_SIMPLE = "folder_simple", "Show in folder.";
    FUNNEL_SIMPLE = "funnel_simple", "Filter.";
    GAME_CONTROLLER = "game_controller", "A game.";
    GAUGE = "gauge", "How fast the clip plays: a dial and its needle.";
    GEAR = "gear", "Settings.";
    GLOBE = "globe", "A language: the game languages auto clips read.";
    GRAPHICS_CARD = "graphics_card", "The graphics card.";
    HANDSHAKE = "handshake", "An assist.";
    HARD_DRIVES = "hard_drives", "Storage.";
    IMAGE = "image", "A picture: choose a game's own picture.";
    INFO = "info", "Information, file details.";
    KEYBOARD = "keyboard", "Keys.";
    LIGHTNING = "lightning", "Speed, power.";
    LINK_SIMPLE = "link_simple", "Copy path.";
    MAGNIFYING_GLASS = "magnifying_glass", "Search.";
    MICROPHONE = "microphone", "The microphone on.";
    MICROPHONE_SLASH = "microphone_slash", "The microphone off.";
    MINUS = "minus", "Less: a stepper's minus.";
    MINUS_SQUARE = "minus_square", "A box partly ticked.";
    MOMENTS = "moments", "The clip's moments as a list: two marks beside their lines.";
    MONITOR = "monitor", "A display.";
    MOUSE = "mouse", "Mouse buttons.";
    PALETTE = "palette", "Colours: the colour mode auto clips need.";
    PAUSE = "pause", "Pause.";
    PENCIL_SIMPLE = "pencil_simple", "Rename.";
    PLAY = "play", "Play.";
    PLUS = "plus", "Add: a stepper's plus, a tag to add.";
    PROHIBIT = "prohibit", "Blocked.";
    RECORD = "record", "Start recording.";
    REPEAT = "repeat", "Loop the kept part: two arrows chasing each other.";
    REPLAY = "replay", "Play the clip again: the circle turning back round a play head.";
    REWIND = "rewind", "Back five seconds.";
    SCISSORS = "scissors", "Trim.";
    SIDEBAR_SIMPLE = "sidebar_simple", "The collections rail: a window, its left pane filled.";
    SKIP_BACK = "skip_back", "Previous moment.";
    SKIP_FORWARD = "skip_forward", "Next moment.";
    SKULL = "skull", "A kill.";
    SLIDERS_HORIZONTAL = "sliders_horizontal", "Adjust.";
    SPEAKER_HIGH = "speaker_high", "Sound on: mute.";
    SPEAKER_SIMPLE_HIGH = "speaker_simple_high", "A sound source.";
    SPEAKER_SIMPLE_X = "speaker_simple_x", "A silent sound source.";
    SPEAKER_X = "speaker_x", "Sound off: unmute.";
    SQUARE = "square", "An empty box.";
    STACK = "stack", "A collection of clips: a stack, the front one whole.";
    STAR = "star", "Favourite, not set: the outlined star.";
    STAR_FILL = "star_fill", "Favourite, set: the filled star.";
    STOP = "stop", "Stop recording.";
    TAG = "tag", "A tag.";
    TARGET = "target", "A target, a headshot.";
    TRASH = "trash", "Delete.";
    TROPHY = "trophy", "A win.";
    USERS = "users", "A team.";
    WARNING = "warning", "A warning.";
    WARNING_CIRCLE = "warning_circle", "An error.";
    X = "x", "Close, dismiss, cancel, clear, remove.";
    X_CIRCLE = "x_circle", "Failed.";
}

/// The app's actions, each with its one icon and its shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Play,
    Pause,
    PreviousFrame,
    NextFrame,
    BackFiveSeconds,
    ForwardFiveSeconds,
    PreviousClip,
    NextClip,
    PreviousMoment,
    NextMoment,
    SetStart,
    SetEnd,
    Trim,
    Export,
    Delete,
    Rename,
    Bookmark,
    SaveClip,
    StartRecording,
    StopRecording,
    ReplayBuffer,
    Mute,
    Unmute,
    FullScreen,
    LeaveFullScreen,
    NavigateBack,
    NavigateForward,
    Retry,
    Reset,
    CopyFile,
    CopyPath,
    ShowInFolder,
    FileDetails,
    More,
    Settings,
    Search,
    Filter,
    Favourite,
    Close,
    Replay,
    Loop,
    Moments,
    Keys,
}

impl Action {
    pub const ALL: [Self; 43] = [
        Self::Play,
        Self::Pause,
        Self::PreviousFrame,
        Self::NextFrame,
        Self::BackFiveSeconds,
        Self::ForwardFiveSeconds,
        Self::PreviousClip,
        Self::NextClip,
        Self::PreviousMoment,
        Self::NextMoment,
        Self::SetStart,
        Self::SetEnd,
        Self::Trim,
        Self::Export,
        Self::Delete,
        Self::Rename,
        Self::Bookmark,
        Self::SaveClip,
        Self::StartRecording,
        Self::StopRecording,
        Self::ReplayBuffer,
        Self::Mute,
        Self::Unmute,
        Self::FullScreen,
        Self::LeaveFullScreen,
        Self::NavigateBack,
        Self::NavigateForward,
        Self::Retry,
        Self::Reset,
        Self::CopyFile,
        Self::CopyPath,
        Self::ShowInFolder,
        Self::FileDetails,
        Self::More,
        Self::Settings,
        Self::Search,
        Self::Filter,
        Self::Favourite,
        Self::Close,
        Self::Replay,
        Self::Loop,
        Self::Moments,
        Self::Keys,
    ];

    /// The action's icon, label and shortcut.
    pub const fn parts(self) -> (Icon, &'static str, Option<&'static str>) {
        match self {
            Self::Play => (PLAY, "Play", Some("Space")),
            Self::Pause => (PAUSE, "Pause", Some("Space")),
            Self::PreviousFrame => (CARET_LINE_LEFT, "Previous frame", Some(",")),
            Self::NextFrame => (CARET_LINE_RIGHT, "Next frame", Some(".")),
            Self::BackFiveSeconds => (REWIND, "Back five seconds", Some("Shift+Left")),
            Self::ForwardFiveSeconds => (FAST_FORWARD, "Forward five seconds", Some("Shift+Right")),
            Self::PreviousClip => (CARET_LEFT, "Previous clip", Some("Left")),
            Self::NextClip => (CARET_RIGHT, "Next clip", Some("Right")),
            Self::PreviousMoment => (SKIP_BACK, "Previous moment", Some("J")),
            Self::NextMoment => (SKIP_FORWARD, "Next moment", Some("L")),
            Self::SetStart => (ARROW_LINE_LEFT, "Set start", Some("I")),
            Self::SetEnd => (ARROW_LINE_RIGHT, "Set end", Some("O")),
            Self::Trim => (SCISSORS, "Trim", None),
            Self::Export => (EXPORT, "Export", Some("Enter")),
            Self::Delete => (TRASH, "Delete clip", Some("Delete")),
            Self::Rename => (PENCIL_SIMPLE, "Rename", Some("F2")),
            Self::Bookmark => (BOOKMARK_SIMPLE, "Bookmark", None),
            Self::SaveClip => (FLOPPY_DISK, "Save clip", None),
            Self::StartRecording => (RECORD, "Start recording", None),
            Self::StopRecording => (STOP, "Stop recording", None),
            Self::ReplayBuffer => (CLOCK_COUNTER_CLOCKWISE, "Replay buffer", None),
            Self::Mute => (SPEAKER_HIGH, "Mute", Some("M")),
            Self::Unmute => (SPEAKER_X, "Unmute", Some("M")),
            Self::FullScreen => (CORNERS_OUT, "Full screen", None),
            Self::LeaveFullScreen => (CORNERS_IN, "Leave full screen", Some("Esc")),
            Self::NavigateBack => (ARROW_LEFT, "Back", Some("Alt+Left")),
            Self::NavigateForward => (ARROW_RIGHT, "Forward", Some("Alt+Right")),
            Self::Retry => (ARROW_CLOCKWISE, "Retry", Some("F5")),
            Self::Reset => (ARROW_COUNTER_CLOCKWISE, "Reset", None),
            Self::CopyFile => (COPY, "Copy file", Some("Ctrl+C")),
            Self::CopyPath => (LINK_SIMPLE, "Copy path", None),
            Self::ShowInFolder => (FOLDER_SIMPLE, "Show in folder", None),
            Self::FileDetails => (INFO, "File details", Some("I")),
            Self::More => (DOTS_THREE, "More actions", Some("Shift+F10")),
            Self::Settings => (GEAR, "Settings", Some("Ctrl+,")),
            Self::Search => (MAGNIFYING_GLASS, "Search", Some("Ctrl+F")),
            Self::Filter => (FUNNEL_SIMPLE, "Filter", None),
            Self::Favourite => (STAR, "Favourite", Some("F")),
            Self::Close => (X, "Close", Some("Esc")),
            Self::Replay => (REPLAY, "Replay", Some("Space")),
            Self::Loop => (REPEAT, "Loop", None),
            Self::Moments => (MOMENTS, "Moments", None),
            Self::Keys => (KEYBOARD, "Keys", Some("?")),
        }
    }

    pub const fn icon(self) -> Icon {
        self.parts().0
    }

    pub const fn label(self) -> &'static str {
        self.parts().1
    }

    pub const fn shortcut(self) -> Option<&'static str> {
        self.parts().2
    }

    /// "Label (Key)", or the label alone for an action without a key.
    pub fn tooltip(self) -> String {
        match self.shortcut() {
            Some(key) => format!("{} ({key})", self.label()),
            None => self.label().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::{ALL, Action, CLOUD, Icon, STAR, STAR_FILL, X};

    #[test]
    fn a_manifest_names_an_icon_by_its_file() {
        assert_eq!(Icon::named("cloud"), Some(CLOUD));
        assert_eq!(Icon::named("no-such-icon"), None);
    }

    #[test]
    fn every_icon_has_its_own_file_and_drawing() {
        let names: HashSet<&str> = ALL.iter().map(|icon| icon.name()).collect();
        assert_eq!(names.len(), ALL.len(), "one file per icon");
        let drawings: HashSet<&[u8]> = ALL.iter().map(|icon| icon.svg()).collect();
        assert_eq!(drawings.len(), ALL.len(), "no two icons share a drawing");
        let manifest = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets the manifest dir");
        let files =
            std::fs::read_dir(std::path::Path::new(&manifest).join("../../assets/ui-icons"))
                .expect("the icon folder")
                .filter_map(|entry| {
                    let name = entry.expect("a folder entry").file_name().into_string().ok()?;
                    Some(name.strip_suffix(".svg")?.to_owned())
                })
                .collect::<HashSet<String>>();
        let listed = names.iter().map(|name| (*name).to_owned()).collect::<HashSet<String>>();
        assert_eq!(files, listed, "every SVG in assets/ui-icons is in the table and the other way");
    }

    #[test]
    fn only_the_star_lights_up_as_another_drawing() {
        assert_eq!(STAR.lit(true), STAR_FILL);
        assert_eq!(STAR.lit(false), STAR);
        assert_eq!(X.lit(true), X);
    }

    #[test]
    fn tooltips_name_the_action_and_its_key() {
        assert_eq!(Action::Play.tooltip(), "Play (Space)");
        assert_eq!(Action::Bookmark.tooltip(), "Bookmark");
        let labels: HashSet<&str> = Action::ALL.iter().map(|action| action.label()).collect();
        assert_eq!(labels.len(), Action::ALL.len(), "every action has its own label");
        assert_eq!(Action::PreviousClip.tooltip(), "Previous clip (Left)");
        assert_eq!(Action::NextMoment.tooltip(), "Next moment (L)");
        assert_eq!(Action::PreviousFrame.tooltip(), "Previous frame (,)");
    }

    #[test]
    fn no_icon_stands_for_two_actions() {
        let mut seen = HashMap::new();
        for action in Action::ALL {
            if let Some(other) = seen.insert(action.icon(), action) {
                panic!("{action:?} and {other:?} share an icon");
            }
        }
    }
}

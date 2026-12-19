//! Sizes, spacing, radii and type roles: the numbers every view takes instead of its own. The
//! colours are in [`super::palette`](mod@super::palette), the durations and curves in
//! [`super::motion`].
//!
//! Every number is kept as drawn at 1440x900 with one CSS pixel per egui point, not rounded onto a
//! scale: a 34 px head control stays 34, a 9 px segmented ground stays 9. The name says where it is
//! drawn.
//!
//! **One size per context, not per screen**. Where two screens drew neighbouring controls at
//! different sizes, the app takes one number for the place they stand in, so neighbours match: the
//! control-height ladder ([`HEAD_CONTROL`], [`ROW_CONTROL`], [`BAR_CONTROL`]), one page head
//! ([`HEADER_HEIGHT`], [`HEAD_PAD`], [`HEAD_GAP`]) and one width per control kind in a settings row
//! ([`PANEL_DROPDOWN_WIDTH`], [`ROW_STEPPER_WIDTH`], [`ROW_FIELD_WIDTH`]).

use egui::{FontFamily, FontId, Vec2, vec2};

use super::fonts::{self, TextWeight};

// Spacing. The app spaces on a 4 px grid with a few drawn exceptions (6, 10, 14, 20, 40).

/// The spacing scale: gaps and paddings between parts.
pub const SPACE_2XS: f32 = 2.0;
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_S: f32 = 8.0;
pub const SPACE_M: f32 = 12.0;
pub const SPACE_L: f32 = 16.0;
pub const SPACE_XL: f32 = 24.0;
pub const SPACE_2XL: f32 = 32.0;
pub const SPACE_3XL: f32 = 48.0;
pub const SPACING_SCALE: [f32; 8] =
    [SPACE_2XS, SPACE_XS, SPACE_S, SPACE_M, SPACE_L, SPACE_XL, SPACE_2XL, SPACE_3XL];
/// Gaps off the scale: inside the transport row (6), between the library head's
/// parts (10), around a pill's label (10 and 14), the library's page padding (20).
pub const GAP_6: f32 = 6.0;
pub const GAP_10: f32 = 10.0;
pub const GAP_14: f32 = 14.0;
pub const PAGE_PAD_LIBRARY: f32 = 20.0;
/// Every page head's side padding and the gap between its parts (the library's `header`): the
/// library, Trim, Settings, the add-on pages and the overlay page share them. The Settings pages'
/// content takes the same side padding, so a page's title and its cards start on one edge.
pub const HEAD_PAD: f32 = PAGE_PAD_LIBRARY;
pub const HEAD_GAP: f32 = GAP_10;
/// The padding of panels' bodies (viewer, trim): 16.
pub const PAGE_PAD: f32 = SPACE_L;
/// The gap between tiles in the wall.
pub const TILE_GAP: f32 = 4.0;

// Radii.

/// Wall tiles, key hints, the trim handles.
pub const RADIUS_TILE: u8 = 4;
/// The chosen segment inside a segmented ground, the filmstrip, menu items.
pub const RADIUS_SMALL: u8 = 6;
/// Buttons, fields, dropdowns, the search, nav items, the clip details picture.
pub const RADIUS_CONTROL: u8 = 8;
/// A segmented control's ground.
pub const RADIUS_SEGMENT: u8 = 9;
/// Panels, cards, menus, popups.
pub const RADIUS_MEDIUM: u8 = 10;
/// Tag chips (28 px high, fully round).
pub const RADIUS_LARGE: u8 = 14;
/// Round: switches, dots; egui clamps a radius to half the shape's height.
pub const RADIUS_PILL: u8 = u8::MAX;

// Icons: the SVG sizes, drawn with the app's own icons (`super::icons`).

/// A dropdown's chevron.
pub const ICON_SMALL: f32 = 12.0;
/// Toolbar buttons' icons, both searches' magnifier.
pub const ICON_INLINE: f32 = 15.0;
/// Back links, the details' close, the pager arrows.
pub const ICON: f32 = 16.0;
/// Previous and next moment.
pub const ICON_SKIP: f32 = 17.0;
/// The gear, the head's back button, play, pause, mute, full screen.
pub const ICON_LARGE: f32 = 18.0;
/// The glyph of an empty or error state, and the round plate it sits on.
pub const ICON_STATE: f32 = 26.0;
pub const STATE_MARK: f32 = 56.0;

// Heights and widths of the frame and the controls.

/// A caption button's width; the three stand at the right end of the page head, which is the
/// window's title bar.
pub const CAPTION_BUTTON_WIDTH: f32 = 46.0;
/// Every page's head row, with its bottom line; the window's title bar.
/// Every part of a head centres on its middle above the line, where the caption buttons centre too.
pub const HEADER_HEIGHT: f32 = 56.0;

// The control-height ladder: a control's height comes from where it stands, never from the screen
// it was first drawn on, so neighbours are always the same height.

/// In a head (a page head, a panel's head row, the selection bar): buttons, icon buttons,
/// dropdowns, the search, the recorder's state.
pub const HEAD_CONTROL: f32 = 34.0;
/// In a row or a card (a settings row, a dialog's foot, a panel's rows): buttons, dropdowns,
/// text fields, steppers, numbers, key caps, menu items.
pub const ROW_CONTROL: f32 = 32.0;
/// In a bar (the transport and Trim's control row, a panel's foot): buttons and icon buttons.
pub const BAR_CONTROL: f32 = 36.0;
/// A text field on a line of its own, not beside another control (the clip's Name).
pub const FIELD_HEIGHT: f32 = 40.0;
/// Tag chips, segmented items in the viewer, the banner's small button, an inline action.
pub const CONTROL_HEIGHT_SMALL: f32 = 28.0;
/// The library head's search field: the content width (300); the field's own padding of 12 at
/// either side makes it 324 wide outside (`ui-library` head).
pub const SEARCH_WIDTH: f32 = 300.0;

// One width per control kind in a settings row: a card's column of controls lines up at both edges
// (`ui_widgets::layout::column`).

/// A dropdown, a level meter under a dropdown.
pub const PANEL_DROPDOWN_WIDTH: f32 = 170.0;
/// A stepper or a number the user types (its least: it grows to show its value whole).
pub const ROW_STEPPER_WIDTH: f32 = 120.0;
/// A text field (its most: it gives way to the row's label, `ROW_LABEL_KEEP`).
pub const ROW_FIELD_WIDTH: f32 = 300.0;
/// A segmented control's ground padding and the gap between its items.
pub const SEGMENT_PAD: f32 = 3.0;
pub const SEGMENT_GAP: f32 = 2.0;
/// Segment items: 28 high in the viewer and trim, 26 in Settings.
pub const SEGMENT_ITEM: f32 = 28.0;
pub const SEGMENT_ITEM_COMPACT: f32 = 26.0;
/// Switches: 40x22 in Settings and the details, 34x20 in panels.
pub const SWITCH: Vec2 = vec2(40.0, 22.0);
pub const SWITCH_COMPACT: Vec2 = vec2(34.0, 20.0);
/// The gap between a switch's edge and its knob.
pub const SWITCH_INSET: f32 = 3.0;
/// A settings row's least height, a detail row (key and value, a moment), a sound row, a
/// Settings section in the sidebar.
pub const SETTINGS_ROW: f32 = 56.0;
/// The room a settings row's label keeps beside a control that grows to show its text (our own
/// number: "Folder in the bucket" at 14/500 and the 12 px gap before the control).
pub const ROW_LABEL_KEEP: f32 = 160.0;
pub const DETAIL_ROW: f32 = 32.0;
pub const TRACK_ROW: f32 = 40.0;
/// A row of a list of names with a switch each and no hint (a game's match modes): a list row,
/// lighter than a settings row.
pub const LIST_ROW: f32 = 40.0;
pub const NAV_ITEM: f32 = 36.0;
/// The Settings sidebar and the library's clip details.
pub const SIDEBAR_WIDTH: f32 = 228.0;
pub const DETAILS_WIDTH: f32 = 360.0;
/// The context menu: width, item height, inner padding.
pub const MENU_WIDTH: f32 = 232.0;
pub const MENU_ITEM: f32 = 32.0;
pub const MENU_PAD: f32 = 4.0;
/// The status dot beside the recorder's words and in settings rows.
pub const STATUS_DOT: f32 = 7.0;
/// Slider and volume tracks; the volume bar's width in the transport.
pub const TRACK_THICKNESS: f32 = 4.0;
pub const SLIDER_KNOB: f32 = 16.0;
pub const VOLUME_WIDTH: f32 = 120.0;
/// A vertical separator in a toolbar (`.vr`).
pub const SEPARATOR_HEIGHT: f32 = 24.0;
/// Key hints (`.kc`): their line height and side padding.
pub const KEY_HINT_HEIGHT: f32 = 16.0;
pub const KEY_HINT_PAD: f32 = 5.0;

// The filmstrip of the viewer and trim.

/// The strip's height and how many frames it shows.
pub const FILMSTRIP_HEIGHT: f32 = 86.0;
pub const FILMSTRIP_FRAMES: usize = 16;
/// The playhead's width and how far it reaches above and below the strip.
pub const PLAYHEAD_WIDTH: f32 = 3.0;
pub const PLAYHEAD_OVERHANG: f32 = 6.0;
/// The trim handles: width, overhang, the grip's size.
pub const HANDLE_WIDTH: f32 = 20.0;
pub const HANDLE_OVERHANG: f32 = 5.0;
pub const HANDLE_GRIP: Vec2 = vec2(2.0, 22.0);
/// The kept part's top and bottom border while trimming.
pub const KEPT_BORDER: f32 = 3.0;
/// The preview popup's picture, its padding and its gap above the strip.
pub const PREVIEW: Vec2 = vec2(256.0, 144.0);
pub const PREVIEW_PAD: f32 = 4.0;
pub const PREVIEW_GAP: f32 = 10.0;

// The input overlay of the viewer and trim.

/// The input lane under the filmstrip: its height, the part of it the mouse's speed takes (the
/// rest is the keys' row), the gap above it and its corner radius.
pub const INPUT_LANE: f32 = 18.0;
pub const INPUT_LANE_SPEED: f32 = 12.0;
pub const INPUT_LANE_GAP: f32 = GAP_6;
pub const INPUT_LANE_RADIUS: u8 = 4;
/// The overlay's inspector (the Customize popover in the editor, the card beside the picture in
/// Settings): its width, its padding inside the card or popover, the preview's height and a colour
/// swatch's side (360 and 20 give the rows room).
pub const POPOVER_WIDTH: f32 = 360.0;
pub const INSPECTOR_PAD: f32 = 20.0;
pub const POPOVER_PREVIEW: f32 = 124.0;
pub const SWATCH: f32 = 20.0;
/// The inspector's row grid: a row's height, the label column (14/500) and the value column, a
/// right-aligned field; the control takes what is left between them. The value column holds the
/// widest value of every row whole with [`INSPECTOR_VALUE_PAD`] on both sides of its words, and
/// a segmented control's part keeps the same room beside its label.
pub const INSPECTOR_ROW: f32 = 40.0;
pub const INSPECTOR_LABEL: f32 = 96.0;
pub const INSPECTOR_VALUE: f32 = 60.0;
pub const INSPECTOR_VALUE_PAD: f32 = SPACE_S;
/// The tray under the overlay page's picture: its least and its largest height.
pub const TRAY_MIN: f32 = 180.0;
pub const TRAY_MAX: f32 = 240.0;
/// A part of the overlay on the picture: its corner handle's side and the outline's width.
pub const PART_HANDLE: f32 = 10.0;
pub const PART_OUTLINE: f32 = 1.0;

// States.

/// Width of the keyboard focus ring and its gap to the control.
pub const FOCUS_WIDTH: f32 = 2.0;
pub const FOCUS_GAP: f32 = 2.0;
/// The ring of a selected tile and a focused field (`0 0 0 2px`).
pub const RING_WIDTH: f32 = 2.0;
/// Full width of a scroll bar while hovered; at rest it is half as wide. Bars float over the
/// content at the area's outer edge.
pub const SCROLL_BAR_WIDTH: f32 = 8.0;
/// Room scrolling pages keep free for the bar whether it shows or not (UL-06; the library's date
/// rail replaces it there).
pub const SCROLL_GUTTER: f32 = SCROLL_BAR_WIDTH;
/// How strongly disabled controls paint (UL-08: they stay visible; a disabled switch is at 0.5).
pub const DISABLED_ALPHA: f32 = 0.5;
/// How strongly a row with a pending write of the user's paints: quieter than its neighbours, above
/// a disabled control, since it still takes clicks. Our own number.
pub const PENDING_OPACITY: f32 = 0.55;
/// Playback tints elapsed frames and dims upcoming frames. Trim dims discarded frames.
pub const STRIP_TINT_PLAYED: f32 = 0.44;
pub const STRIP_DIM_UPCOMING: f32 = 0.45;
pub const STRIP_DIM_CUT: f32 = 0.75;

/// The type roles: Inter in four weights, tabular figures everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeRole {
    /// 24/30, 700: the game banner's name.
    Display,
    /// 22/30, 700: the Settings page title.
    Title,
    /// 16/22, 600: the best clip's title on its tile.
    Lead,
    /// 15/20, 600: the head's title ("Backspin", the clip's name), day headings, panel titles.
    Heading,
    /// 14/20, 500: a settings row's label, a switch row's label.
    Label,
    /// 14/20, 400: a field's text, a Settings section in the sidebar.
    Field,
    /// 13/18, 500: buttons and dropdowns.
    Control,
    /// 13/18, 400: meta, details, menu items, the recorder's words, times.
    Body,
    /// 12/16, 600: a panel's section label ("Name", "Tags", "Moments").
    Section,
    /// 13/18, 600: a Settings group's title.
    Group,
    /// 12/16, 400: hints, shortcuts in menus, card heads, segmented items.
    Small,
    /// 12/16, 500: tag chips, segmented items, suggestion chips.
    Chip,
    /// 11/16, 400: key hints (`.kc`).
    Key,
}

impl TypeRole {
    pub const ALL: [Self; 13] = [
        Self::Display,
        Self::Title,
        Self::Lead,
        Self::Heading,
        Self::Label,
        Self::Field,
        Self::Control,
        Self::Body,
        Self::Section,
        Self::Group,
        Self::Small,
        Self::Chip,
        Self::Key,
    ];

    pub const fn size(self) -> f32 {
        match self {
            Self::Display => 24.0,
            Self::Title => 22.0,
            Self::Lead => 16.0,
            Self::Heading => 15.0,
            Self::Label | Self::Field => 14.0,
            Self::Control | Self::Body | Self::Group => 13.0,
            Self::Section | Self::Small | Self::Chip => 12.0,
            Self::Key => 11.0,
        }
    }

    /// The height of one line: what rows and stacked lines plan with.
    pub const fn line_height(self) -> f32 {
        match self {
            Self::Display | Self::Title => 30.0,
            Self::Lead => 22.0,
            Self::Heading | Self::Label | Self::Field => 20.0,
            Self::Control | Self::Body | Self::Group => 18.0,
            Self::Section | Self::Small | Self::Chip | Self::Key => 16.0,
        }
    }

    pub const fn weight(self) -> TextWeight {
        match self {
            Self::Display | Self::Title => TextWeight::Bold,
            Self::Lead | Self::Heading | Self::Section | Self::Group => TextWeight::Semibold,
            Self::Label | Self::Control | Self::Chip => TextWeight::Medium,
            Self::Field | Self::Body | Self::Small | Self::Key => TextWeight::Regular,
        }
    }

    pub fn family(self) -> FontFamily {
        fonts::family(self.weight())
    }

    pub fn font(self) -> FontId {
        FontId::new(self.size(), self.family())
    }

    /// The same role at another size.
    pub fn font_at(self, size: f32) -> FontId {
        FontId::new(size, self.family())
    }
}

/// The Viewer over the library: our own numbers. The scrim and the ink on it are the
/// palette's (`Palette::viewer_scrim`, `Palette::on_scrim`).
pub mod viewer {
    use super::{RADIUS_LARGE, SPACE_M, SPACE_XL};

    /// The card's corners and its room around the picture and the bottom panel.
    pub const CARD_RADIUS: u8 = RADIUS_LARGE;
    pub const CARD_PAD: f32 = SPACE_M;
    /// Two aligned cards with space for the clip arrows and the contextual action row.
    pub const INSET: f32 = SPACE_XL;
    pub const LANE: f32 = 76.0;
    pub const CHEVRON: f32 = 58.0;
    pub const CHEVRON_ICON: f32 = 44.0;
    pub const PANEL: f32 = 348.0;
    pub const PANEL_HEAD: f32 = 56.0;
    pub const INFO_ROW: f32 = 22.0;
    pub const PANEL_FOOT: f32 = 64.0;
    pub const HINT: f32 = 64.0;
    pub const COMPACT_FROM: f32 = 1100.0;
    pub const COMPACT_LANE: f32 = 50.0;
    pub const COMPACT_INSET: f32 = SPACE_M;
    pub const MIN_PICTURE: f32 = 120.0;
    pub const STRIP: f32 = 64.0;
}

/// The full-screen player's numbers (drawn at 1920 by 1080):
/// its chrome stands on the picture, so its colours are the dark palette's in both themes. Sizes
/// only one part draws stay with that part as named constants.
pub mod full {
    use egui::{FontId, Vec2, vec2};

    use super::TypeRole;

    /// One left and right edge for the title row, the filmstrip and the control row, and the
    /// dock's room above the window's bottom (`.top`, `.dock`: 32).
    pub const EDGE: f32 = 32.0;
    /// The title row: its top and its height (`.top`: 24 and 48).
    pub const TITLE_TOP: f32 = 24.0;
    pub const TITLE_HEIGHT: f32 = 48.0;
    /// The scrims behind the title row and the dock (`.scrim-t` 168, `.scrim-b` 312).
    pub const SCRIM_TOP: f32 = 168.0;
    pub const SCRIM_BOTTOM: f32 = 312.0;
    /// The dock: the filmstrip's height, the gap under it, the control row's height.
    pub const STRIP: f32 = 64.0;
    pub const DOCK_GAP: f32 = 12.0;
    pub const CONTROLS: f32 = 48.0;
    /// The strip's cells' corners (`.cells`: 8).
    pub const STRIP_RADIUS: u8 = 8;
    /// An icon button on the picture (`.ib`: 40, 10 px corners, a 20 px icon).
    pub const BUTTON: f32 = 40.0;
    pub const BUTTON_RADIUS: u8 = 10;
    pub const BUTTON_ICON: f32 = 20.0;
    /// The back button and the play disc (`.ib-big`, `.play`: 48, a 22 px icon; the back button
    /// with 12 px corners).
    pub const BUTTON_LARGE: f32 = 48.0;
    pub const BUTTON_LARGE_RADIUS: u8 = 12;
    pub const BUTTON_LARGE_ICON: f32 = 22.0;
    /// A small icon button: a sound row's mute (`.trk .ib`: 32, 8 px corners, an 18 px icon) and
    /// the trim bar's Loop (`.tbar .ib`: 36, 9 px corners).
    pub const BUTTON_ROW: f32 = 32.0;
    pub const BUTTON_ROW_RADIUS: u8 = 8;
    pub const BUTTON_ROW_ICON: f32 = 18.0;
    pub const BUTTON_BAR: f32 = 36.0;
    pub const BUTTON_BAR_RADIUS: u8 = 9;
    /// The sound caret's width (`.ib-s`: 28).
    pub const CARET_WIDTH: f32 = 28.0;
    /// A text button on the picture (`.btn`: 40 high, 16 beside the words, 10 px corners) and its
    /// small one (`.btn-sm`: 36, 14, 9).
    pub const TEXT_BUTTON: f32 = 40.0;
    pub const TEXT_BUTTON_PAD: f32 = 16.0;
    pub const TEXT_BUTTON_SMALL: f32 = 36.0;
    pub const TEXT_BUTTON_SMALL_PAD: f32 = 14.0;
    /// The gaps of a group of buttons (`.grp`, `.side`: 8) and of the title row (16).
    pub const GROUP_GAP: f32 = 8.0;
    pub const TITLE_GAP: f32 = 16.0;
    /// A separator between groups (`.sep`: 1 by 24, 4 at either side).
    pub const SEPARATOR: Vec2 = vec2(1.0, 24.0);
    pub const SEPARATOR_MARGIN: f32 = 4.0;
    /// The place in the library ("12 of 418": at least 80 wide).
    pub const PLACE_WIDTH: f32 = 80.0;
    /// The listening volume (`.vol`: 112 wide, a 12 px knob).
    pub const VOLUME_WIDTH: f32 = 112.0;
    pub const VOLUME_KNOB: f32 = 12.0;
    /// The speeds on the picture (`.seg`: 40 high, 3 inside, parts 34 high, at least 52 wide, 10
    /// beside the words, 7 px corners).
    pub const SPEEDS: f32 = 40.0;
    pub const SPEED_ITEM: f32 = 34.0;
    pub const SPEED_LEAST: f32 = 52.0;
    pub const SPEED_PAD: f32 = 10.0;
    pub const SPEED_RADIUS: u8 = 7;
    /// A popup's card (`.pop`, `.peek`: 320 wide, 12 px corners) 12 above or below its button,
    /// with an 8 (a preview's 6) padding, a 32 high head and 40 high rows; a sound row is 48.
    pub const POPUP_WIDTH: f32 = 320.0;
    pub const POPUP_RADIUS: u8 = 12;
    pub const POPUP_GAP: f32 = 12.0;
    pub const POPUP_PAD: f32 = 8.0;
    pub const POPUP_HEAD: f32 = 32.0;
    pub const POPUP_ROW: f32 = 40.0;
    pub const SOUND_ROW: f32 = 48.0;
    /// The More menu (`.menu`: 248 wide, 4 inside, 36 high items).
    pub const MENU_WIDTH: f32 = 248.0;
    pub const MENU_ITEM: f32 = 36.0;
    /// The strip's preview card (`.pv`: 384 wide, 6 inside, a 372 by 209 frame, a 32 high
    /// foot, 16 above the strip).
    pub const PREVIEW_CARD: f32 = 384.0;
    pub const PREVIEW_FRAME: Vec2 = vec2(372.0, 209.0);
    pub const PREVIEW_FOOT: f32 = 32.0;
    pub const PREVIEW_ABOVE: f32 = 16.0;
    /// The preview of the clip before or after (`.peek img`: 308 by 173).
    pub const PEEK_FRAME: Vec2 = vec2(308.0, 173.0);
    /// The rest line at the window's foot (`.hair`: 3 high, moments as 5 px dots).
    pub const REST_LINE: f32 = 3.0;
    pub const REST_DOT: f32 = 5.0;
    /// The feedback pill (`.osd`: 48 high, round, 120 above the foot while the chrome is hidden,
    /// 24 above the plates while it shows, a 96 wide volume bar) and the play flash (88, a 36
    /// px icon).
    pub const PILL_HEIGHT: f32 = 48.0;
    pub const PILL_ABOVE_REST: f32 = 120.0;
    pub const PILL_ABOVE_DOCK: f32 = 24.0;
    pub const PILL_BAR: f32 = 96.0;
    pub const FLASH: f32 = 88.0;
    pub const FLASH_ICON: f32 = 36.0;
    /// The trim bar (`.tbar`: 56 high, 14 px corners, 20 above the strip).
    pub const TRIM_BAR: f32 = 56.0;
    pub const TRIM_BAR_RADIUS: u8 = 14;
    pub const TRIM_BAR_ABOVE: f32 = 20.0;
    /// The keys sheet (`.sheet`: 1000 wide, 16 px corners, three columns 40 apart).
    pub const SHEET_WIDTH: f32 = 1000.0;
    pub const SHEET_RADIUS: u8 = 16;
    pub const SHEET_COLUMN_GAP: f32 = 40.0;
    /// The end card's room (`.endv`: from 96 below the top to 200 above the foot, its parts 56
    /// apart), the replay disc (88, a 32 px icon) and the next clip's card (440 wide, a 424 by
    /// 238 frame, 16 px corners).
    pub const END_TOP: f32 = 96.0;
    pub const END_BOTTOM: f32 = 200.0;
    pub const END_GAP: f32 = 56.0;
    pub const REPLAY: f32 = 88.0;
    pub const REPLAY_ICON: f32 = 32.0;
    pub const NEXT_CARD: f32 = 440.0;
    pub const NEXT_FRAME: Vec2 = vec2(424.0, 238.0);
    pub const NEXT_RADIUS: u8 = 16;

    /// The chrome's fade in and out (s1 on the canvas: 120 ms in, 240 ms out).
    pub const CHROME_IN: f32 = 0.12;
    pub const CHROME_OUT: f32 = 0.24;
    /// How long a feedback pill stands and how long it fades; how long the play flash shows.
    pub const PILL_STANDS: f32 = 1.1;
    pub const PILL_FADE: f32 = 0.24;
    pub const FLASH_SHOWS: f32 = 0.45;

    /// A type style of the full-screen player only: a role's weight at another size.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Type {
        pub role: TypeRole,
        pub size: f32,
        pub line_height: f32,
    }

    impl Type {
        pub fn font(self) -> FontId {
            self.role.font_at(self.size)
        }
    }

    /// The clip's title (18/24, 600).
    pub const TITLE: Type = Type { role: TypeRole::Lead, size: 18.0, line_height: 24.0 };
    /// The keys sheet's title (20, 700).
    pub const SHEET_TITLE: Type = Type { role: TypeRole::Display, size: 20.0, line_height: 28.0 };
    /// The time in the control row (15/20, 500).
    pub const TIME: Type = Type { role: TypeRole::Label, size: 15.0, line_height: 20.0 };
    /// A pill's words (16, 600) and its second part (16, 500).
    pub const PILL: Type = Type { role: TypeRole::Lead, size: 16.0, line_height: 22.0 };
    pub const PILL_ASIDE: Type = Type { role: TypeRole::Label, size: 16.0, line_height: 22.0 };
    /// The next clip's title on the end card (17, 600).
    pub const NEXT_TITLE: Type = Type { role: TypeRole::Lead, size: 17.0, line_height: 24.0 };
    /// A text button's words and the replay's label (14, 600).
    pub const BUTTON_WORDS: Type = Type { role: TypeRole::Lead, size: 14.0, line_height: 20.0 };
}

#[cfg(test)]
mod tests {
    use super::TypeRole;
    use crate::theme::fonts::TextWeight;

    #[test]
    fn every_weight_has_a_role_and_every_line_is_taller_than_its_letters() {
        for weight in TextWeight::ALL {
            assert!(TypeRole::ALL.iter().any(|role| role.weight() == weight), "{weight:?}");
        }
        for role in TypeRole::ALL {
            assert!(role.line_height() > role.size(), "{role:?}");
        }
    }
}

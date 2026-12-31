//! The numbers of the tray menu's design: sizes in DIPs, colours and the text styles. Their one
//! home in the recorder (the parent's module doc says why `ui-theme`'s tokens cannot be named
//! here).

/// The menu's sizes, in DIPs (1/96 inch).
pub mod metrics {
    /// The menu's width (`.menu`); a long game name makes it wider.
    pub const MIN_WIDTH: f32 = 300.0;
    /// The 1 px line around the menu and between groups.
    pub const LINE: f32 = 1.0;
    /// Room between the line and the rows.
    pub const PADDING: f32 = 6.0;
    /// The menu's corner: Windows 11's round corner preference (8 px), which the window takes in
    /// place of 10 px, so the drawing and the window's outline agree.
    pub const CORNER: f32 = 8.0;
    pub const ROW_HEIGHT: f32 = 36.0;
    pub const ROW_GAP: f32 = 2.0;
    pub const ROW_PADDING: f32 = 10.0;
    /// The hover fill's corner.
    pub const ROW_CORNER: f32 = 6.0;
    pub const ICON_COLUMN: f32 = 20.0;
    pub const ICON: f32 = 18.0;
    /// Between the icon, the text and the trailing key cap and switch.
    pub const COLUMN_GAP: f32 = 12.0;
    pub const SEPARATOR_INSET: f32 = 6.0;
    pub const SEPARATOR_MARGIN: f32 = 4.0;
    pub const TEXT: f32 = 14.0;
    pub const KEY_TEXT: f32 = 12.0;
    /// A key cap: its text, this much room on each side, inside a 1 px line.
    pub const KEY_PADDING: f32 = 6.0;
    pub const KEY_HEIGHT: f32 = 20.0;
    pub const KEY_CORNER: f32 = 4.0;
    /// Between a key cap and its switch.
    pub const TRAIL_GAP: f32 = 8.0;
    pub const SWITCH_WIDTH: f32 = 30.0;
    pub const SWITCH_HEIGHT: f32 = 18.0;
    pub const KNOB: f32 = 12.0;
    /// The arrow at the end of a line that opens a page.
    pub const OPENS: f32 = 14.0;
    pub const KNOB_INSET: f32 = 3.0;
}

/// The menu's colours, `0xRRGGBB`.
pub mod colours {
    pub const SURFACE: u32 = 0x001a_1a1d;
    pub const LINE: u32 = 0x002a_2a2f;
    pub const HOVER: u32 = 0x0026_262b;
    pub const TEXT: u32 = 0x00ed_edf0;
    pub const MUTED: u32 = 0x009a_9aa3;
    pub const FAINT: u32 = 0x005d_5d66;
    /// An on switch.
    pub const ACCENT: u32 = 0x004f_8cff;
    pub const SWITCH_OFF: u32 = 0x003a_3a40;
    /// The switch's knob (the inverse fill).
    pub const KNOB: u32 = 0x00f1_f1f3;
    /// A dimmed row's switch is drawn at this opacity.
    pub const DIMMED_SWITCH: f32 = 0.4;
}

/// The three kinds of text in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle {
    Label,
    /// The first line, in semibold.
    Primary,
    Key,
}

impl TextStyle {
    /// The size in DIPs.
    pub fn size(self) -> f32 {
        match self {
            Self::Label | Self::Primary => metrics::TEXT,
            Self::Key => metrics::KEY_TEXT,
        }
    }

    /// The font weight (400 regular, 600 semibold).
    pub fn weight(self) -> u16 {
        match self {
            Self::Label | Self::Key => 400,
            Self::Primary => 600,
        }
    }
}

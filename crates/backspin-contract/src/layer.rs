//! A layer over the picture as the app's editor knows it: where it stands at first, which values
//! its look has, which looks are ready, and the pieces it is made of.
//!
//! The add-on says all this once, with its [`Contribution`]. The app draws the editor from it, keeps
//! what the user chose for a clip, for a game and for all games, takes it back and forth, and hands
//! it to the add-on with every stretch of frames ([`Drawn`]). So a slider moves without a question
//! to the add-on, and the add-on has nothing to keep.
//!
//! - **Values** are whole numbers, switches and texts by a key, as in the settings of an add-on
//!   ([`SettingValues`]). A color is a text, `#4f8cff`; how strong it is is a value of its own.
//! - **Rows** ([`Row`]) stand in sections, each for one value or for something the app holds: the
//!   layer's size, the set of its pieces.
//! - **Pieces** ([`Pieces`]) are for a layer that is a group: keys, cards, counters. The user shows,
//!   hides, moves, sizes and names each on a stage of the layer's own. No two share room.
//! - **Films** ([`Film`]) are what the user lays over a clip by themselves, a picture of theirs, as many as
//!   they like. The app shows them by itself and never asks the add-on for a frame.
//! - **Words** come from the add-on, in the user's language. One that is a message says so; it is
//!   written as in a language file (`{count, plural, one {# key} other {# keys}}`).
//!
//! [`Contribution`]: crate::place::Contribution

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::input::Key;
use crate::package::{SettingValue, SettingValues};
use crate::{decode, encode, is_default};

pub use crate::package::{SettingValue as Value, SettingValues as Values};

/// The picture's width and its height in the units of a [`Spot`].
pub const PICTURE: u16 = 10_000;

/// The steps of a board's grid to a unit, the side of a usual piece.
pub const UNIT: u16 = 4;

/// Where a layer stands: its middle across and down, and its height, all of [`PICTURE`]. The height
/// of a layer with pieces is that of one unit of its board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    pub x: u16,
    pub y: u16,
    pub height: u16,
}

impl Default for Spot {
    /// In the middle, a fifth of the picture high.
    fn default() -> Self {
        Self { x: PICTURE / 2, y: PICTURE / 2, height: PICTURE / 5 }
    }
}

/// What the app's editor knows of a layer (module doc).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layer {
    /// Where it stands, and its size of 100 %, until the user changes them.
    pub spot: Spot,
    pub words: LayerWords,
    /// The looks that are ready, the first one for who chose none.
    pub looks: Vec<Look>,
    pub sections: Vec<Section>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pieces: Option<Box<Pieces>>,
    /// The user adds these, and nothing is there until they did. Of the rest only [`Self::spot`] counts
    /// then: where a new one stands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub film: Option<Film>,
}

/// What the user lays over a clip by themselves (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Film {
    /// A picture from a file of the user's.
    Picture,
}

/// What the app says of a layer beside its title.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayerWords {
    /// Its list of looks: `Mouse look`.
    pub look: String,
    /// The button to its values: `Mouse settings`.
    pub customize: String,
    /// The layer on the picture, with how it is moved, for a screen reader.
    pub on_picture: String,
    /// Its corner that sizes it: `Size the mouse overlay`.
    pub corner: String,
    /// What it is in one line. A message: `{key}` is what the row of that key shows without its
    /// unit, a number with the decimals its steps have, `{set}` the set of its pieces, `{count}`
    /// how many of them are shown.
    pub sums_up: String,
    /// What stands in place of its look for a clip without recorded keys. Empty for a layer that
    /// does without.
    pub no_keys: String,
    /// More words the settings' search finds its row by, with a space between them. In another
    /// language it finds the row by the English ones and the English title too.
    pub search: String,
}

/// Values that make a look, under a name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Stable over versions: a clip on a look follows it when a later version tunes it.
    pub id: String,
    pub label: String,
    /// Every value of the layer, also those no row shows.
    pub values: SettingValues,
}

impl Look {
    /// A look whose values are the fields of `values`, a struct of numbers, switches and texts.
    pub fn of(id: impl Into<String>, label: impl Into<String>, values: &impl Serialize) -> Self {
        let values = decode(&encode(values)).unwrap_or_default();
        Self { id: id.into(), label: label.into(), values }
    }

    /// The values as such a struct.
    pub fn values_as<T: DeserializeOwned>(&self) -> Result<T, crate::Malformed> {
        decode(&encode(&self.values))
    }
}

/// Rows under a heading.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Section {
    pub label: String,
    /// The names of the states its rows belong to ([`Row::state`]); a switch in the heading says
    /// which one's are there. None for a section whose rows are all there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<String>,
    pub rows: Vec<Row>,
}

/// One line of a section.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    #[serde(default, skip_serializing_if = "is_default")]
    pub label: String,
    /// What a screen reader calls its control, where the label alone does not say it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub name: String,
    /// Which of its section's states it belongs to.
    #[serde(default, skip_serializing_if = "is_default")]
    pub state: u8,
    /// Only there while the value of this key is something: a switch that is on, a number above 0,
    /// a choice that is not its row's first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
    pub does: Control,
}

impl Row {
    pub fn new(label: impl Into<String>, does: impl Into<Control>) -> Self {
        Self { label: label.into(), name: String::new(), state: 0, needs: None, does: does.into() }
    }

    /// What a screen reader calls it.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// [`Self::state`]
    #[must_use]
    pub const fn of_state(mut self, state: u8) -> Self {
        self.state = state;
        self
    }

    /// [`Self::needs`]
    #[must_use]
    pub fn needs(mut self, key: impl Into<String>) -> Self {
        self.needs = Some(key.into());
        self
    }

    /// What its control is called.
    pub fn name(&self) -> &str {
        if self.name.is_empty() { &self.label } else { &self.name }
    }
}

/// What a row holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Control {
    /// The layer's size in percent of its [`Layer::spot`].
    Size,
    /// Which set of its pieces it shows ([`Pieces::sets`]).
    Set,
    /// A value that is on or off.
    Switch {
        key: String,
    },
    /// One of these: side by side, or in a list where their names are long.
    Choice {
        key: String,
        choices: Vec<LayerChoice>,
        #[serde(default, skip_serializing_if = "is_default")]
        is_list: bool,
    },
    Slider(Slider),
    /// One of these colors.
    Colors {
        key: String,
        colors: Vec<Swatch>,
        /// The value from 0 to 255 that says how strong it is: a color picked while it is 0 gets
        /// all of it, so it shows.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        strength: Option<String>,
    },
    /// A sentence for a clip whose keyboard did not say how far its keys were pressed.
    NoDepth(String),
}

/// A choice of [`Control::Choice`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayerChoice {
    pub value: String,
    pub label: String,
}

/// A number the user drags. It stands where the value comes nearest to `keeps` times a whole one.
/// From 10,000 on, one with [`Self::is_log`] is written in thousands: `12k`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Slider {
    pub key: String,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// The value is this many times what the slider stands at, rounded.
    pub keeps: f64,
    /// What is written beside it is what it stands at, divided by this.
    pub shows: f64,
    pub unit: String,
    /// Each step is as much of the number before, for a range over many powers of ten: `step` is
    /// a share of one.
    #[serde(skip_serializing_if = "is_default")]
    pub is_log: bool,
    /// What the pointer picks is rounded to a step too, as the keys do.
    #[serde(skip_serializing_if = "is_default")]
    pub snaps: bool,
    /// What is written in place of 0: `Off`.
    #[serde(skip_serializing_if = "is_default")]
    pub zero: String,
    /// A value of 0 fits the clip by itself: a switch before the slider, on while it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fits: Option<Fits>,
}

impl Default for Slider {
    fn default() -> Self {
        Self {
            key: String::new(),
            min: 0.0,
            max: 100.0,
            step: 1.0,
            keeps: 1.0,
            shows: 1.0,
            unit: String::new(),
            is_log: false,
            snaps: false,
            zero: String::new(),
            fits: None,
        }
    }
}

impl Slider {
    /// From `min` to `max` in steps of `step`; what it stands at is the value, and what is shown.
    pub fn new(key: impl Into<String>, (min, max): (f64, f64), step: f64) -> Self {
        Self { key: key.into(), min, max, step, ..Self::default() }
    }

    /// The value is this many times what it stands at.
    #[must_use]
    pub const fn keeps(mut self, times: f64) -> Self {
        self.keeps = times;
        self
    }

    /// What is written beside it, this many times smaller than what it stands at.
    #[must_use]
    pub fn shows(mut self, part: f64, unit: impl Into<String>) -> Self {
        (self.shows, self.unit) = (part, unit.into());
        self
    }
}

impl From<Slider> for Control {
    fn from(slider: Slider) -> Self {
        Self::Slider(slider)
    }
}

/// The switch of a number that fits the clip ([`Slider::fits`]). Off, the slider begins at what the
/// clip's own is: its mouse's [`crate::input::About::reach`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fits {
    /// What a screen reader calls the switch.
    pub name: String,
    /// What stands beside it while it is on: `Auto`.
    pub word: String,
}

/// A color to pick, with the values that go with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Swatch {
    /// `#4f8cff`
    pub value: String,
    pub label: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<(String, SettingValue)>,
}

/// A color as the values hold it: `#4f8cff`.
pub fn hex([red, green, blue]: [u8; 3]) -> String {
    format!("#{red:02x}{green:02x}{blue:02x}")
}

/// The color [`hex`] wrote; nothing for a text that is none.
pub fn from_hex(text: &str) -> Option<[u8; 3]> {
    let digits = text
        .strip_prefix('#')
        .filter(|own| own.len() == 6 && own.bytes().all(|own| own.is_ascii_hexdigit()))?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    let [_, red, green, blue] = number.to_be_bytes();
    Some([red, green, blue])
}

/// The board a layer is made of (module doc). Its grid has [`UNIT`] steps to a unit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pieces {
    /// Every piece there is.
    pub all: Vec<Piece>,
    /// How the pieces stand where the user picks them.
    pub groups: Vec<PieceGroup>,
    /// The sets to begin with, the kept one by its id.
    pub sets: Vec<PieceSet>,
    /// The set for who chose none.
    pub set: String,
    pub words: Box<PieceWords>,
}

impl Pieces {
    pub fn get(&self, id: &str) -> Option<&Piece> {
        self.all.iter().find(|own| own.id == id)
    }
}

/// One piece of a board. Its words are messages: `{key}` is what stands on [`Piece::key`] in the
/// clip's keyboard layout.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Piece {
    /// Stable over versions.
    pub id: String,
    /// The key it stands for: one the user does not have recorded is marked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<Key>,
    /// What it reads until the user gives it a name.
    pub label: String,
    /// What a screen reader calls it.
    pub name: String,
    /// What it is called where the user picks it: `L Shift`.
    pub chip: String,
    pub home: Cell,
}

/// The room of a piece on the grid: its left and top end, its width and its height.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct Cell(pub u16, pub u16, pub u8, pub u8);

/// Pieces that stand together where the user picks them, line by line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PieceGroup {
    pub label: String,
    /// The ids of the pieces.
    pub lines: Vec<Vec<String>>,
}

/// Pieces that are shown together, each at its home or where the user put it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PieceSet {
    pub id: String,
    pub label: String,
    pub pieces: Vec<String>,
}

/// What the app says of the pieces.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PieceWords {
    /// The stage they stand on: `Keys`.
    pub stage: String,
    /// The heading over all of them: `Keys shown`.
    pub shown: String,
    /// A message with `{line}`, for a screen reader: `Keys shown, {line}`.
    pub shown_spoken: String,
    /// Messages with `{shown}` and `{total}`: `7 of 104`, and the same with what a click does.
    pub count: String,
    pub count_line: String,
    pub click: String,
    /// Under the set while a piece stands elsewhere than at home.
    pub moved: String,
    /// While a drag is over the room of another, and after a drop there.
    pub taken: String,
    pub refused: String,
    /// A message with `{name}`: `F13, not recorded`.
    pub unrecorded: String,
    /// The handles of a piece.
    pub size_width: String,
    pub size_height: String,
    pub label: String,
    pub label_name: String,
    /// The rows of its size, their values and their buttons.
    pub wide: String,
    pub width_name: String,
    pub narrower: String,
    pub wider: String,
    pub high: String,
    pub height_name: String,
    pub lower: String,
    pub higher: String,
    pub hide: String,
    pub reset: String,
    pub reset_all: String,
    pub keys: PieceKeys,
}

/// What the keys of the editor do with pieces about, for the hints and the list of all of them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PieceKeys {
    /// The hint of Delete: `hide key`.
    pub hides: String,
    /// The lines of the list: click, arrows, Shift and the arrows, Tab, 1 to 3, Enter, Delete.
    pub select: String,
    pub step: String,
    pub size: String,
    pub next: String,
    pub stages: String,
    pub open: String,
    pub hide: String,
}

/// How a layer is to be drawn: what the user chose of it, for the size it has on the screen or in
/// the video.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drawn {
    /// Which place of the app it is for. Each has a view of its own, so that a small picture beside
    /// the large one does not take its frames.
    pub surface: u8,
    /// Its width and height in pixels. With pieces, their grid fills it.
    pub size: [f32; 2],
    /// The pixels of one point of the look: 1 on a picture 1,080 high.
    pub scale: f32,
    /// Every value of the look: those of the one that is ready, or the user's.
    pub values: SettingValues,
    /// The pieces that are shown, and the grid's size.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<Placed>,
    #[serde(skip_serializing_if = "is_default")]
    pub grid: [u16; 2],
    /// The user wants no motion that is not the clip's own.
    #[serde(skip_serializing_if = "is_default")]
    pub is_still: bool,
}

/// A piece where it stands: its room from the grid's left and top end, and what it reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Placed {
    pub id: String,
    pub label: String,
    pub cell: Cell,
}

impl Layer {
    /// How it is drawn on a picture `high` pixels high until the user changes anything.
    pub fn at_first(&self, high: f32) -> Drawn {
        let look = self.looks.first();
        let pieces = self.pieces.as_deref();
        let set = pieces.and_then(|own| own.sets.iter().find(|set| set.id == own.set));
        let shown = set.into_iter().flat_map(|set| &set.pieces);
        let mut shown: Vec<Placed> = shown
            .filter_map(|id| pieces?.get(id))
            .map(|own| Placed { id: own.id.clone(), label: own.label.clone(), cell: own.home })
            .collect();
        let left = shown.iter().map(|own| own.cell.0).min().unwrap_or(0);
        let top = shown.iter().map(|own| own.cell.1).min().unwrap_or(0);
        let mut grid = [0, 0];
        for Placed { cell, .. } in &mut shown {
            (cell.0, cell.1) = (cell.0 - left, cell.1 - top);
            grid[0] = grid[0].max(cell.0 + u16::from(cell.2));
            grid[1] = grid[1].max(cell.1 + u16::from(cell.3));
        }
        let unit = high * f32::from(self.spot.height) / f32::from(PICTURE);
        let size = if pieces.is_some() {
            grid.map(|side| f32::from(side) / f32::from(UNIT) * unit)
        } else {
            [unit; 2]
        };
        Drawn {
            size,
            scale: high / 1080.0,
            values: look.map(|own| own.values.clone()).unwrap_or_default(),
            pieces: shown,
            grid,
            ..Drawn::default()
        }
    }

    /// Calls `each` with every word a user reads here and the place it stands in, `at` first.
    pub(crate) fn each_word(&mut self, at: &str, each: &mut dyn FnMut(&str, &mut String)) {
        let words = &mut self.words;
        each(&format!("{at}.look"), &mut words.look);
        each(&format!("{at}.customize"), &mut words.customize);
        each(&format!("{at}.on_picture"), &mut words.on_picture);
        each(&format!("{at}.corner"), &mut words.corner);
        each(&format!("{at}.sums_up"), &mut words.sums_up);
        each(&format!("{at}.no_keys"), &mut words.no_keys);
        each(&format!("{at}.search"), &mut words.search);
        for look in &mut self.looks {
            each(&format!("{at}.looks.{}", look.id), &mut look.label);
        }
        for (number, section) in self.sections.iter_mut().enumerate() {
            let at = format!("{at}.sections.{number}");
            each(&at, &mut section.label);
            for (number, state) in section.states.iter_mut().enumerate() {
                each(&format!("{at}.states.{number}"), state);
            }
            for (number, row) in section.rows.iter_mut().enumerate() {
                row_words(row, &format!("{at}.rows.{number}"), each);
            }
        }
        if let Some(pieces) = &mut self.pieces {
            piece_words(pieces, &format!("{at}.pieces"), each);
        }
    }
}

fn row_words(row: &mut Row, at: &str, each: &mut dyn FnMut(&str, &mut String)) {
    each(&format!("{at}.label"), &mut row.label);
    each(&format!("{at}.name"), &mut row.name);
    match &mut row.does {
        Control::Size | Control::Set | Control::Switch { .. } => {}
        Control::Choice { choices, .. } => {
            for own in choices {
                each(&format!("{at}.{}", own.value), &mut own.label);
            }
        }
        Control::Slider(slider) => {
            each(&format!("{at}.unit"), &mut slider.unit);
            each(&format!("{at}.zero"), &mut slider.zero);
            if let Some(fits) = &mut slider.fits {
                each(&format!("{at}.fits.name"), &mut fits.name);
                each(&format!("{at}.fits.word"), &mut fits.word);
            }
        }
        Control::Colors { colors, .. } => {
            for own in colors {
                each(&format!("{at}.{}", own.value), &mut own.label);
            }
        }
        Control::NoDepth(text) => each(&format!("{at}.text"), text),
    }
}

fn piece_words(pieces: &mut Pieces, at: &str, each: &mut dyn FnMut(&str, &mut String)) {
    for own in &mut pieces.all {
        each(&format!("{at}.{}.label", own.id), &mut own.label);
        each(&format!("{at}.{}.name", own.id), &mut own.name);
        each(&format!("{at}.{}.chip", own.id), &mut own.chip);
    }
    for (number, own) in pieces.groups.iter_mut().enumerate() {
        each(&format!("{at}.groups.{number}"), &mut own.label);
    }
    for own in &mut pieces.sets {
        each(&format!("{at}.sets.{}", own.id), &mut own.label);
    }
    let PieceWords {
        stage,
        shown,
        shown_spoken,
        count,
        count_line,
        click,
        moved,
        taken,
        refused,
        unrecorded,
        size_width,
        size_height,
        label,
        label_name,
        wide,
        width_name,
        narrower,
        wider,
        high,
        height_name,
        lower,
        higher,
        hide,
        reset,
        reset_all,
        keys,
    } = pieces.words.as_mut();
    let PieceKeys { hides, select, step, size, next, stages, open, hide: hide_key } = keys;
    let all = [
        stage,
        shown,
        shown_spoken,
        count,
        count_line,
        click,
        moved,
        taken,
        refused,
        unrecorded,
        size_width,
        size_height,
        label,
        label_name,
        wide,
        width_name,
        narrower,
        wider,
        high,
        height_name,
        lower,
        higher,
        hide,
        reset,
        reset_all,
        hides,
        select,
        step,
        size,
        next,
        stages,
        open,
        hide_key,
    ];
    for (number, word) in all.into_iter().enumerate() {
        each(&format!("{at}.words.{number}"), word);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_begins_with_its_first_look_and_its_set_at_the_corner_of_the_grid() {
        let piece = |id: &str, home| Piece { id: id.to_owned(), home, ..Piece::default() };
        let set = |id: &str, all: &[&str]| PieceSet {
            id: id.to_owned(),
            pieces: all.iter().map(|&own| own.to_owned()).collect(),
            ..PieceSet::default()
        };
        let pieces = Pieces {
            all: vec![piece("a", Cell(7, 12, 4, 4)), piece("b", Cell(10, 8, 9, 4))],
            sets: vec![set("one", &["a"]), set("both", &["a", "b"])],
            set: "both".to_owned(),
            ..Pieces::default()
        };
        let spot = Spot { height: 1_000, ..Spot::default() };
        let layer = Layer { spot, pieces: Some(Box::new(pieces)), ..Layer::default() };
        let drawn = layer.at_first(1080.0);
        let cells: Vec<Cell> = drawn.pieces.iter().map(|own| own.cell).collect();
        assert_eq!((cells, drawn.grid), (vec![Cell(0, 4, 4, 4), Cell(3, 0, 9, 4)], [12, 8]));
        assert_eq!((drawn.size, drawn.scale), ([324.0, 216.0], 1.0));
        assert_eq!(Layer { spot, ..Layer::default() }.at_first(540.0).size, [54.0, 54.0]);
    }

    #[test]
    fn a_color_comes_back_from_its_text_and_another_text_is_none() {
        let blue = [0x4f, 0x8c, 0xff];
        assert_eq!((hex(blue).as_str(), from_hex("#4f8cff")), ("#4f8cff", Some(blue)));
        for broken in ["", "4f8cff", "#4f8cf", "#4f8cfg", "#+f8cff", "#é8cf"] {
            assert_eq!(from_hex(broken), None, "{broken}");
        }
    }
}

//! The two text files of a game profile as they are on disk (rule `detect`, DT-03, DT-08):
//! `profile.json` (what the detector does) and `manifest.json` (where every file came from and
//! what it measured). Unknown fields are errors, so a typo in a threshold name cannot fall back
//! to a default silently.
//!
//! Units: every length, width and gap counts cells of the region's grid. Ranges are `[min, max]`,
//! both inclusive. A width counts the cells of a run from its first to its last set cell; a gap
//! counts the empty cells between two runs.

use std::collections::BTreeMap;

use bsp_model::detect::{ColourClass, RegionSpec};
use serde::{Deserialize, Serialize};

use super::counts::CountsFile;

/// `profile.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileFile {
    /// The game's slug (`bsp_model::game::GameId`).
    pub game: String,
    /// Raised with every change of a threshold, a class, a mask or the kind an action reports.
    pub version: u32,
    pub made_for: MadeFor,
    /// Colour classes, in the order of the class planes of `ClassMasks`.
    pub classes: Vec<ColourClass>,
    /// The banner of action words; absent for a profile that reads only its emblem ring, which
    /// then reads no word of any language. A profile has a banner, a ring or both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<BannerFile>,
    /// The HUD elements that show only while the player is dead; absent when the game's HUD
    /// has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dead: Option<DeadFile>,
    /// The mark the game draws around the crosshair the moment the player's hit eliminates;
    /// absent when the game's HUD has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<MarkerFile>,
    /// The ring around an emblem the game draws at a fixed place after the player's event;
    /// absent when the game's HUD has none. Only with `fusion`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring: Option<RingFile>,
    /// A row of discs, each a badge of its own (`crate::disc`); only beside a banner whose
    /// words a tally counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discs: Option<DiscsFile>,
    /// The list of entries the game stacks at fixed rows (a kill feed), where it marks the
    /// player's own entries; absent when the game's HUD has none. A second source beside the
    /// banner or the ring (`crate::feed`, `crate::pair`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<FeedFile>,
    /// Two numbers the game prints beside the picture's middle, read and told as numbers
    /// (`crate::counts`). A profile may have them alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<CountsFile>,
    /// One banner at a time, followed from its first view to its last (`crate::fusion`). A
    /// profile has either this or `tally`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fusion: Option<FusionSpec>,
    /// Words that stand side by side, each a badge of its own, counted (`crate::tally`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tally: Option<TallySpec>,
}

/// The game build, screen and HUD language the profile was made and checked on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MadeFor {
    pub game_version: String,
    pub resolution: [u32; 2],
    pub hud_scale: String,
    /// The game's language setting, the code of the profile's folder (`en`).
    pub language: String,
}

/// The event banner rule (`crate::banner`) as written in `profile.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BannerFile {
    pub region: RegionSpec,
    /// The ways to read the banner's line, in the order they are tried: the first that finds a
    /// banner on a tick is that tick's reading (`crate::banner`).
    pub layouts: Vec<LayoutFile>,
    pub band: BandSpec,
    /// A column belongs to a word inside a band when at least this many of its cells hold the
    /// word's class.
    pub column_min_cells: u8,
    pub name: NameSpec,
    pub word: WordSpec,
    pub centre: CentreSpec,
    /// The length a word's column profile is resampled to before it is correlated.
    pub signature_bins: u16,
    /// The plate the game draws its banner on, where the colour of that plate tells the banner
    /// from other notices of the same text colour; absent when nothing behind the text is
    /// checked (`crate::banner`, Plate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plate: Option<PlateFile>,
    /// The game stacks its banners and draws the newest on top: of two words of one rank on
    /// two lines, the upper one names the tick's banner, whatever their scores
    /// (`crate::banner`, Stacked banners).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub newest_on_top: bool,
    pub actions: Vec<ActionFile>,
}

/// The plate behind a banner's word and name: a share of the cells between them, on the band's
/// rows, holds its class.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlateFile {
    /// The colour class of the plate.
    pub class: String,
    /// The least share of the gap's cells of that class, above 0 and at most 1.
    pub min_share: f32,
}

/// One way to read the banner's line: where the word's cells and the name's cells come from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutFile {
    /// The class the action word is cut from.
    pub word_class: String,
    /// The classes a name may have. Colour classes should together take every saturated hue, so
    /// that no team colour, game mode or colour-blind palette gives a name the rule cannot see;
    /// they stay several so that a surface of another hue behind the banner cannot join the
    /// name's run. A local-contrast class may be the word's class and the name's at once: the
    /// gap between them tells them apart (`crate::banner`). None at all makes the layout one of
    /// words that stand alone: it reads the actions marked `alone`, and the text bands come from
    /// the word's class.
    pub name_classes: Vec<String>,
}

/// Text bands: windows of rows rich in one name class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BandSpec {
    /// Rows per band (about one text line).
    pub rows: u16,
    /// Name-colour cells a band needs to be looked at.
    pub min_cells: u32,
    /// The rows a band may start on.
    pub top: [u16; 2],
    /// At most this many bands per name class and tick, richest first.
    pub max_bands: u8,
}

/// The coloured name right of the action word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameSpec {
    /// Empty columns a name may hold between its letters (spaces, narrow glyphs).
    pub max_gap: u16,
    pub width: [u16; 2],
}

/// The white action word left of the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WordSpec {
    /// Empty columns a word may hold between its letters.
    pub max_gap: u16,
    /// How far left of the name the word is searched.
    pub search: u16,
    /// Rows above and below the band that the word's column profile includes.
    pub line_pad: u16,
}

/// Where the banner sits: the middle of the word's left edge and the name's right edge.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CentreSpec {
    /// As a fraction of the grid width.
    pub at: f32,
    /// Allowed distance from `at`, as a fraction of the grid width.
    pub tolerance: f32,
}

/// One banner kind: an action word and its event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionFile {
    /// The word the mask shows (`ELIMINATED`), for people and logs. Two actions may show one
    /// word, alone and with a name beside it (`KILL` and `KILL x2`); their `word`s differ.
    pub word: String,
    /// The id of the event's kind, any moment its game declares (`bsp_integration::Game::events`):
    /// `kill`, `headshot`, `assist`. A headshot's word names `headshot`, the game's own kind,
    /// which counts as a kill; the field `headshot` that once flagged a kill is gone,
    /// and a profile that still carries it is refused as an unknown field.
    pub event: String,
    /// The 1-bit PNG of the word, a file of the profile.
    pub mask: String,
    /// The word stands alone, with no name beside it (a score tag): the layouts without name
    /// classes read it, and it has no `name_class` and no `gap`. Every other action has a name
    /// right of its word and is read by the layouts with name classes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alone: bool,
    /// Which word names the banner when several are read on it: a word of a higher rank is
    /// taken before any word of a lower one on a tick, whatever their scores, and while a
    /// banner lives, a word of a lower rank than its own is no other banner (`crate::fusion`).
    /// Two cases need it. Tags stand side by side (`DAMAGE ASSIST` beside `KILL`): with one
    /// rank the better view of the tick would name the banner, now the one, now the other,
    /// each change a new event. And a game counts on the banner that is there (`KILL`, then
    /// `KILL x2`): the count has the higher rank, so it is the next event after the plain
    /// word, and the plain word read again, the count's cells lost for some ticks, is none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rank: u8,
    /// The class of the name beside this word in the game's default colours, a name class of
    /// one of the banner's layouts. It records the default and colours the fixtures of the
    /// tests; the rule takes a name of any name class for every action, unless
    /// `name_class_only`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name_class: String,
    /// This word counts only beside a name of its `name_class`. For a short word that a white
    /// point line imitates: Control's `KILLED` stands before an enemy's coloured name, and read
    /// beside any name it fired on `SHARED EVO`, `CRATE REVEAL +50` and the like (Apex
    /// Legends). The word is then lost in a colour mode that changes the
    /// name's hue. Only with a `gap`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub name_class_only: bool,
    pub width: [u16; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<[u16; 2]>,
    /// The width of the name beside this word, where the banner's own range (`name.width`) is
    /// too wide to tell two actions apart: `ASSIST` right of `DAMAGE` is an assist, `x2` right
    /// of it is the count of `VEHICLE DAMAGE`. Only with a `gap`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_width: Option<[u16; 2]>,
    /// Empty columns this word may hold between its letters, in place of the banner's
    /// `word.max_gap`: the word is read as the run left of the name with this gap. A wider gap
    /// reads a word of several parts whole (`ASSIST,` and `KNOCKED DOWN`, which a 1080p picture
    /// sets further apart than the letters of one word), and keeps a word that is the end of a
    /// longer line from counting alone (`ELIMINATED` in `ENEMY SQUAD ELIMINATED`, which then
    /// takes no `ELIMINATED` width). Only with a `gap`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word_gap: Option<u16>,
    /// The least normalised cross-correlation with the mask that counts as this word.
    pub min_score: f32,
}

/// The dead-state rule (`crate::dead`) as written in `profile.json`: while it holds, a banner
/// shows a watched teammate's event and fires nothing. Counts are detector ticks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeadFile {
    /// The classes the elements may have. An element keeps the class it had when the state
    /// began.
    pub classes: Vec<String>,
    pub checks: Vec<DeadCheckFile>,
    /// Checks that must hold on one tick, in one class, to enter the dead state.
    pub enter_checks: u8,
    /// Consecutive ticks on which `enter_checks` checks hold, each in any class, that enter the
    /// state too: elements of two hues count once they stay.
    pub mixed_ticks: u16,
    /// Checks that keep the state once entered.
    pub hold_checks: u8,
    /// Consecutive ticks with fewer than `hold_checks` holding that end the state.
    pub release_ticks: u16,
    /// Ticks a fired event waits before it is passed on; the state beginning in that time
    /// drops it. At most the fusion's `fire_ticks`.
    pub settle_ticks: u16,
}

/// One HUD element of the dead state, on a region of its own: rows the element fills with one
/// of the rule's classes, and rows next to it the element never reaches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeadCheckFile {
    /// The element (`respawn bar`), for people and logs.
    pub name: String,
    pub region: RegionSpec,
    /// The rows `[first, last]` the element fills.
    pub lit_rows: [u16; 2],
    /// Rows `[first, last]` beside the element that it never fills.
    pub clear_rows: [u16; 2],
    /// The least share of the lit rows' cells in one class.
    pub min_lit: f32,
    /// The largest share of the clear rows' cells in that class.
    pub max_clear: f32,
    /// The ticks in a row the check must have held, in any class, before it counts toward
    /// entering the state; 0 and 1 count it on its first tick. An element the game shows only
    /// while the player is dead stays for seconds, and a scene or an overlay that lights the
    /// check for a tick or two does not (`crate::dead`).
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub stay_ticks: u16,
}

/// The kill marker rule (`crate::marker`) as written in `profile.json`: four strokes on the
/// diagonals around the crosshair, shown for a moment when the player's hit eliminates. It gives
/// a banner's event its time and its confirmation; alone it fires nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkerFile {
    /// A square of square cells centred on the crosshair, at most
    /// [`MAX_MARKER_GRID`](super::MAX_MARKER_GRID) cells a side.
    pub region: RegionSpec,
    /// The class of the strokes.
    pub class: String,
    /// The id of the banner event the marker belongs to (`kill`), one of its game's declared
    /// moments. It confirms the banners whose kind is this one or counts as it (a `headshot`
    /// banner under a `kill` marker), and at least one banner action must be such a kind.
    pub event: String,
    /// The cells either side of a diagonal that count as on it.
    pub stroke: u16,
    /// The distances `[nearest, farthest]` from a diagonal, in cells, of the cells beside a
    /// stroke that the marker leaves clear.
    pub beside: [u16; 2],
    /// The length of a stroke along its diagonal, in cells counted along one axis.
    pub length: [u16; 2],
    /// The largest share of the cells beside the strokes, per radius and arm, that may hold the
    /// class.
    pub max_beside: f32,
    /// A marker seen again within this time with its strokes further out is the one seen
    /// before, in milliseconds (`crate::marker::Cues::note`).
    pub debounce_ms: u32,
    /// How long before its banner a marker may lie, in milliseconds: the game shows its banners
    /// one after another, so a kill's banner waits for the ones before it.
    pub lookback_ms: u32,
    /// The confidence of an event its marker confirmed, in percent (DT-05).
    pub confidence: u8,
}

/// The emblem ring rule (`crate::ring`) as written in `profile.json`: a ring of one class at a
/// fixed place, whatever it holds, fires an event through the fusion like a banner's word.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RingFile {
    /// A square of square cells centred on the ring, at most
    /// [`MAX_MARKER_GRID`](super::MAX_MARKER_GRID) cells a side.
    pub region: RegionSpec,
    /// The class of the ring.
    pub class: String,
    /// The id of the event a ring reports, one of its game's declared moments.
    pub event: String,
    /// Its rank among the banner's actions (`ActionFile::rank`): on a tick that reads both, a
    /// banner word of a higher rank names the tick, else the ring does.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rank: u8,
    /// The radii `[smallest, largest]` the ring may have, in cells from the region's centre;
    /// at most 16.
    pub radius: [u16; 2],
    /// The cells either side of a radius that count as on it.
    pub width: u16,
    /// The equal angles the ring is split into, 8 to 64.
    pub sectors: u8,
    /// The least sectors with a cell of the class on the ring.
    pub min_sectors: u8,
    /// The distances `[nearest, farthest]` from the ring, inside and outside it, of the cells
    /// the ring leaves clear.
    pub clear: [u16; 2],
    /// The largest share of the cells inside, and of those outside, that may hold the class.
    pub max_clear: f32,
}

/// The disc row rule (`crate::disc`) as written in `profile.json`. Distances are in cells of
/// its region's grid, shares in 0 to 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscsFile {
    /// At most [`MAX_GRID_ROWS`](crate::disc::MAX_GRID_ROWS) rows.
    pub region: RegionSpec,
    /// The class of the disc's bright rim, and the class that fills it.
    pub rim_class: String,
    pub fill_class: String,
    /// The rows a disc's centre may lie on and the radii it may have; 1 to 4 of each.
    pub rows: Vec<u16>,
    pub radii: Vec<u16>,
    /// The distance from the radius within which a cell is on the rim.
    pub rim_width: f32,
    /// The equal angles the rim is split into, 8 to 64, and the least of them it must light.
    pub sectors: u8,
    pub min_sectors: u8,
    /// The fill is counted within `radius - fill_inset`, the kinds' text within
    /// `radius - text_inset`.
    pub fill_inset: u16,
    pub text_inset: u16,
    /// The band outside the disc: from `radius + outside[0]` to `radius + outside[1]`.
    pub outside: [u16; 2],
    /// A centre is tried on every `step`-th column, and the best of a run of them again on
    /// every column less than `step` from it.
    pub step: u16,
    pub candidate: DiscCandidate,
    /// The least share of fill inside the disc, and inside each of its quarters.
    pub min_fill: f32,
    pub min_quarter_fill: f32,
    /// The quarters of the outside band that are checked, in the order right, below, left,
    /// above; the largest share of fill each may hold, and all of them together.
    pub outside_quarters: [bool; 4],
    pub max_outside_quarter: f32,
    pub max_outside: f32,
    /// The most cells of one class inside a disc: a wall of that colour reads as words of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<DiscCapFile>,
    /// Discs closer than this many columns are one.
    pub min_apart: u16,
    /// A banner word whose centre lies this many columns or fewer from a disc's names it.
    pub word_reach: u16,
    /// The kinds a disc no word names takes from its colours, the first that holds; at most 4.
    pub kinds: Vec<DiscKindFile>,
}

/// Which centres the disc rule tries: those whose band of `width` columns holds at least
/// `min_cells` cells of the fill class from row `from_row` down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscCandidate {
    pub from_row: u16,
    pub width: u16,
    pub min_cells: u16,
}

/// The most cells of `class` inside a disc.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscCapFile {
    pub class: String,
    pub max_cells: u16,
}

/// A disc with `min_cells` cells of `class` inside is a badge of `event`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscKindFile {
    pub class: String,
    pub min_cells: u16,
    /// The id of the event, one its banner's actions report.
    pub event: String,
}

/// The feed rule (`crate::feed`) as written in `profile.json`: a list of entries at fixed
/// rows, the player's own entries marked at one end of the tile by a bar of the tile's height
/// with a nose that points away from the tile. A mark at an end names that end's event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedFile {
    /// The list's area: every slot, and the columns a mark may stand in.
    pub region: RegionSpec,
    /// The class of the mark.
    pub class: String,
    /// The first row of the first slot's tile.
    pub first_row: u16,
    /// The rows from one slot's first row to the next slot's.
    pub pitch: u16,
    /// The slots the list has, 1 to 16; the first is the top one.
    pub slots: u8,
    /// The rows of a tile.
    pub height: u16,
    pub bar: BarSpec,
    pub nose: NoseSpec,
    /// The marks, one or two: the tile's left end and its right end.
    pub marks: Vec<FeedMarkFile>,
    /// The most columns the bar of one entry lies apart between two reads: a tile keeps its
    /// width, so a mark in another column is another entry.
    pub drift: u16,
    /// Ticks an entry's mark is read before its event fires.
    pub fire_ticks: u16,
    /// The most ticks in a row a known entry whose event fired may go unread and still be
    /// there: entries move up as older ones leave, and a mark between two slots reads at
    /// neither.
    pub gap_ticks: u16,
    /// The most ticks in a row an entry whose event has not fired yet may go unread and still
    /// be there: the picture may darken for a second as the tile comes (VALORANT's own death in
    /// Deathmatch), and the mark that returns is that entry, with its first time.
    pub wait_ticks: u16,
    /// The ticks the game shows an entry at least. An entry whose event fired stays known that
    /// long from its first read, also unread (a menu over the list), so its mark is not told
    /// twice; older, it is gone after `gap_ticks` unread.
    pub life_ticks: u16,
    /// The confidence of an entry's event, in percent.
    pub confidence: u8,
    /// An event of the feed and an event of the same kind from the banner or the ring whose
    /// times lie at most this far apart, in milliseconds, are one event, the feed's, at the
    /// earlier time (`crate::pair`).
    pub pair_ms: u32,
    /// An entry under something else reads late, once it moved up: an event of the feed up to
    /// this far after an open event of its kind from the banner or the ring, in milliseconds,
    /// takes that event's time too. At least `pair_ms`.
    pub late_ms: u32,
    /// The test that tells which slots hold a tile at all; with it, a marked entry is new only
    /// as the list's newest tile (`crate::feed`, New). Absent: a mark anywhere is new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<ListFile>,
}

/// Which slots of the feed hold a tile: cells of a class in the columns every tile covers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListFile {
    /// The name of the class.
    pub class: String,
    /// The columns `[first, last]` every tile covers (VALORANT: the victim's portrait at the
    /// list's right edge).
    pub columns: [u16; 2],
    /// The least cells of the class there on a slot's tested rows (the bar's rows).
    pub min_cells: u16,
}

/// The bar of a feed mark: a column of the mark's class over a tile's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarSpec {
    /// The rows at the tile's top and bottom the bar's test leaves out: a tile sits a row or
    /// two off its slot from one footage to the next.
    pub inset: u16,
    /// Every `step`-th row between the insets is tested.
    pub step: u16,
    /// The least tested rows that hold the class in a column of the bar, 1 to 8.
    pub min_rows: u8,
    /// The bar ends where the tile does: within this many rows of the tile's first row, and
    /// within as many of its last, the bar's outer column has a row without the class. A
    /// surface taller than a tile has none.
    pub cap: u16,
}

/// The nose of a feed mark: cells of the mark's class beside the bar, on the tile's middle
/// rows only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoseSpec {
    /// The columns beside the bar the nose is counted in.
    pub reach: u16,
    /// The tile's rows `[first, last]` the nose fills, counted from the tile's first row.
    pub rows: [u16; 2],
    /// The least cells of the class in those columns and rows.
    pub min_cells: u16,
    /// The rows at the tile's top and at its bottom the nose never reaches.
    pub corner_rows: u16,
    /// The columns `[nearest, farthest]` beside the bar those rows are counted in.
    pub corner_columns: [u16; 2],
    /// The most cells of the class there, top and bottom together.
    pub max_corner: u16,
    /// The columns `[nearest, farthest]` beside the bar that lie beyond the nose's tip.
    pub tip_columns: [u16; 2],
    /// The most cells of the class there on the nose's rows.
    pub max_tip: u16,
}

/// The end of a tile a feed mark stands at; its nose points away from the tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}

/// One mark of the feed and the event an entry that carries it reports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedMarkFile {
    /// The id of the event, one of its game's declared moments.
    pub event: String,
    pub side: Side,
    /// The columns `[first, last]` the mark's bar may stand in.
    pub columns: [u16; 2],
    /// What the game may draw over the mark's nose (`crate::feed`, rule 3); absent for a nose
    /// that always shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<BadgeFile>,
}

/// A badge over a feed mark's nose: a patch of a colour class of its own beside the bar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BadgeFile {
    /// The name of the badge's colour class.
    pub class: String,
    /// The columns `[nearest, farthest]` beside the bar's outer column the badge is counted in.
    pub columns: [u16; 2],
    /// The rows `[first, last]` of the tile it is counted on.
    pub rows: [u16; 2],
    /// The least cells of the class in that box.
    pub min_cells: u16,
}

/// Hysteresis and confirmation (`crate::fusion`, rule `detect`, DT-05). Counts are detector
/// ticks.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FusionSpec {
    /// Consecutive matching ticks that fire an event.
    pub fire_ticks: u16,
    /// Consecutive empty ticks after which the next banner is a new event whatever it shows.
    pub rearm_ticks: u16,
    /// Empty ticks that end a stretch of hits: an event carries the first hit of its stretch,
    /// and hits that look like another banner are forgotten.
    pub new_name_gap_ticks: u16,
    /// The most ticks from a banner's first hit to its last: a hit at its place after that is
    /// the next banner's.
    pub life_ticks: u16,
    /// The cells the left edge of a banner's word may move over the banner's views. The banner
    /// is centred, so another name moves the word; a word further away is another banner.
    pub word_shift: u16,
    /// The highest confidence a banner alone reaches, in percent; a confirming second source
    /// raises it (DT-05; [`MarkerFile::confidence`]).
    pub confidence_cap: u8,
}

/// Counting badges (`crate::tally`): the words of one kind on screen are counted on every tick,
/// and a count above the badges known to be there is new badges. Counts are detector ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TallySpec {
    /// Ticks with a count above the known badges that fire their events.
    pub fire_ticks: u16,
    /// The most ticks in a row such a rise may lose its count before it starts over; 0 asks for
    /// consecutive ticks. A word in site-compressed footage or over a busy scene reads on and
    /// off.
    pub gap_ticks: u16,
    /// The most ticks from a badge's first view to its last: the game shows a badge for a fixed
    /// while, and a word still counted after that is the next badge.
    pub life_ticks: u16,
    /// The highest confidence a badge reaches, in percent (DT-05).
    pub confidence_cap: u8,
}

/// `manifest.json`: what every file is, where its masks came from and what the profile scored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub game: String,
    /// The game version the masks were cut on, where the footage tells it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_version: Option<String>,
    /// The sha256 of every other file of the profile, by file name.
    pub files: BTreeMap<String, String>,
    pub masks: Vec<MaskSource>,
    pub evaluation: Option<Evaluation>,
}

/// Where a text mask was cut from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskSource {
    pub file: String,
    pub word: String,
    /// The source clip's file name (the clip itself stays outside the repository, DT-09).
    pub clip: String,
    /// The public page the clip was taken from, when it is not an own recording.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Seconds from the clip's start.
    pub time_s: f64,
    pub resolution: [u32; 2],
    pub hud_scale: String,
    /// The cell box `[left, top, right, bottom]` (inclusive) of the region's grid it covers.
    pub cells: [u16; 4],
}

/// The offline evaluation of the shipped thresholds (`tools/detect-eval`, DT-06).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evaluation {
    /// The run folder's name under the dataset's `runs/`.
    pub run: String,
    /// What was labelled (clips, window, label source).
    pub labels: String,
    pub kinds: Vec<KindScore>,
}

/// Precision and recall of one event kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindScore {
    /// The id of the kind, one of its game's declared kinds.
    pub kind: String,
    pub labelled: u32,
    pub detected: u32,
    pub matched: u32,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "the signature serde's skip_serializing_if calls"
)]
const fn is_zero(rank: &u8) -> bool {
    *rank == 0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "the signature serde's skip_serializing_if calls"
)]
const fn is_zero_u16(ticks: &u16) -> bool {
    *ticks == 0
}

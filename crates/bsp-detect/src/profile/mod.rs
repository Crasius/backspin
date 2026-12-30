//! Game profiles (rule `detect`, DT-03, DT-08): everything game-specific a detector reads is data
//! in the game's package, `addons/<id>/game/hud/<code>/`, never a code path keyed on
//! a game's name.
//!
//! A profile folder holds `profile.json` (regions, colour classes, rule thresholds, the action
//! words, beside a name or alone, and their masks, the dead-state checks, the kill marker, the
//! emblem ring, the feed of marked entries, how the readings become events (`fusion` or `tally`,
//! [`Fuse`]), or the numbers it only reads ([`counts`]), the game and HUD language it was made for;
//! [`format`](mod@format) documents every field), the masks as 1-bit PNGs ([`mask`]) and
//! `manifest.json`, which pins the sha256 of every other file and records where each mask was cut
//! and what the profile scored in the offline evaluation. The shipped profiles lie in
//! the games' packages (`addons/<id>/game/hud/`, `bsp_integration::HudLanguage`), so detection
//! needs no download; [`Profile::for_game`] loads a game's profile in the player's HUD language and
//! checks that it is that game's and that language's.
//!
//! [`Profile::from_files`] is the one loader for shipped and development profiles. It refuses a
//! profile whose files do not match the manifest, a mask over [`mask::MAX_MASK_BYTES`] or not a
//! 1-bit PNG, unknown or missing fields, and thresholds outside the ranges the rule can handle.
//! What it returns is resolved (class names to class indices, masks decoded, the ids of event
//! kinds to their game's definitions) and checked, so the detector never validates or looks an
//! id up on its tick.
//!
//! **Event kinds by id**. A banner action's `event`, the kill marker's `event`, the
//! emblem ring's `event`, each feed mark's `event` and each
//! evaluated kind of the manifest name an id; the loader resolves each against the kinds the
//! profile's game declares (`bsp_integration::Game::events`) and refuses an id the game does not
//! declare, naming it. It runs where a profile is loaded, on the recorder's control thread when a
//! session starts, so the detector's events carry a definition and no string is matched on a
//! pipeline thread. An action and the marker accept any moment their game declares (a headshot's
//! word names `headshot`), and no streak: a streak is counted from the moments, never sent. The
//! kill marker confirms the banners whose kind is its own or counts as it (`EventDef::counts_as`:
//! a `headshot` under a `kill` marker); the loader resolves that set from the actions once
//! ([`Confirmed`]), so the tick compares definitions by address only.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

pub mod counts;
pub mod format;
mod fuse;
pub mod mask;
mod resolve;
#[cfg(test)]
pub(crate) mod shipped;

use bsp_integration::Game;
use bsp_model::detect::{ColourClass, MAX_CLASSES, MAX_CONSTRAINTS, RegionSpec};
use bsp_model::event::{EventDef, EventKind, Role, find};
use bsp_model::game::GameId;
use bsp_model::time::TimeSpan;

pub use counts::{Align, CountsForm, CountsSide, CountsSpec};
pub use format::{
    BandSpec, BarSpec, CentreSpec, DeadFile, DiscCandidate, DiscsFile, FeedFile, FusionSpec,
    MadeFor, Manifest, MarkerFile, NameSpec, NoseSpec, ProfileFile, RingFile, Side, TallySpec,
    WordSpec,
};
pub use fuse::Fuse;
pub use mask::{MAX_MASK_BYTES, TextMask};

use crate::sha256::sha256_hex;
use resolve::{
    resolve_banner, resolve_dead, resolve_discs, resolve_feed, resolve_marker, resolve_ring,
};

/// The profile's own description of itself.
pub const PROFILE_FILE: &str = "profile.json";
/// The hashes and sources of the other files.
pub const MANIFEST_FILE: &str = "manifest.json";

/// Why a profile was refused.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("{file}: {source}")]
    Json { file: String, source: serde_json::Error },
    #[error("{0} is missing from the profile")]
    MissingFile(String),
    #[error("{0} is in the profile but not in its manifest")]
    Unlisted(String),
    #[error("{0} does not match its sha256 in the manifest")]
    HashMismatch(String),
    #[error("mask {file} has {size} bytes; a mask stays under {MAX_MASK_BYTES}")]
    MaskTooLarge { file: String, size: usize },
    #[error("mask {file}: {reason}")]
    Mask { file: String, reason: String },
    #[error("profile: {0}")]
    Invalid(String),
    #[error("{0} has no screen rules")]
    NoHud(String),
    #[error("{expected} shipped a profile made for {found}")]
    NotTheGames { expected: String, found: String },
}

/// A loaded and checked game profile.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    game: GameId,
    version: u32,
    made_for: MadeFor,
    classes: Vec<ColourClass>,
    banner: Option<BannerSpec>,
    dead: Option<DeadSpec>,
    marker: Option<MarkerSpec>,
    ring: Option<RingSpec>,
    discs: Option<DiscSpec>,
    feed: Option<FeedSpec>,
    counts: Option<CountsSpec>,
    fuse: Option<Fuse>,
    manifest: Manifest,
    /// The banner's region where it has one, then each dead-state check's, then the kill
    /// marker's, then the emblem ring's, then the disc row's, then the feed's, then the counts'.
    regions: Vec<RegionSpec>,
}

/// The banner rule's parameters, resolved and checked; field docs in [`format::BannerFile`].
#[derive(Clone, Debug, PartialEq)]
pub struct BannerSpec {
    pub region: RegionSpec,
    pub layouts: Vec<Layout>,
    pub band: BandSpec,
    pub column_min_cells: u8,
    pub name: NameSpec,
    pub word: WordSpec,
    pub centre: CentreSpec,
    pub signature_bins: u16,
    pub plate: Option<Plate>,
    pub newest_on_top: bool,
    pub actions: Vec<Action>,
}

/// The plate behind a banner; field docs in [`format::PlateFile`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    pub class: u8,
    pub min_share: f32,
}

/// One way to read the banner's line; field docs in [`format::LayoutFile`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub word_class: u8,
    /// Empty: the layout of the words that stand alone.
    pub name_classes: Vec<u8>,
}

impl Layout {
    /// Whether the layout reads words that stand alone, with no name beside them.
    pub const fn alone(&self) -> bool {
        self.name_classes.is_empty()
    }
}

/// One banner kind with its mask decoded; field docs in [`format::ActionFile`].
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub word: String,
    pub event: EventKind,
    /// The word stands alone; `name_class` is then the word's class and the gap none.
    pub alone: bool,
    pub rank: u8,
    pub name_class: u8,
    /// Only a name of `name_class` counts beside this word.
    pub name_class_only: bool,
    pub width: [u16; 2],
    pub gap: [u16; 2],
    /// `None`: any name the banner takes.
    pub name_width: Option<[u16; 2]>,
    /// `None`: the banner's `word.max_gap`.
    pub word_gap: Option<u16>,
    pub min_score: f32,
    pub mask: TextMask,
}

/// The dead-state rule's parameters, resolved and checked; field docs in [`format::DeadFile`].
#[derive(Clone, Debug, PartialEq)]
pub struct DeadSpec {
    pub classes: Vec<u8>,
    pub checks: Vec<DeadCheck>,
    pub enter_checks: u8,
    pub mixed_ticks: u16,
    pub hold_checks: u8,
    pub release_ticks: u16,
    pub settle_ticks: u16,
}

/// One dead-state check; field docs in [`format::DeadCheckFile`].
#[derive(Clone, Debug, PartialEq)]
pub struct DeadCheck {
    pub name: String,
    pub region: RegionSpec,
    pub lit_rows: [u16; 2],
    pub clear_rows: [u16; 2],
    pub min_lit: f32,
    pub max_clear: f32,
    pub stay_ticks: u16,
}

/// The kill marker rule's parameters, resolved and checked; field docs in
/// [`format::MarkerFile`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkerSpec {
    pub region: RegionSpec,
    pub class: u8,
    pub event: EventKind,
    /// The kinds of the banner actions it confirms: `event` and the kinds that count as it.
    pub confirms: Confirmed,
    pub stroke: u16,
    pub beside: [u16; 2],
    pub length: [u16; 2],
    pub max_beside: f32,
    pub debounce: TimeSpan,
    pub lookback: TimeSpan,
    pub confidence: u8,
}

/// The emblem ring rule's parameters, resolved and checked; field docs in [`format::RingFile`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingSpec {
    pub region: RegionSpec,
    pub class: u8,
    pub event: EventKind,
    pub rank: u8,
    pub radius: [u16; 2],
    pub width: u16,
    pub sectors: u8,
    pub min_sectors: u8,
    pub clear: [u16; 2],
    pub max_clear: f32,
}

impl RingSpec {
    /// The radii the rule tries, at most [`crate::ring::MAX_RADII`].
    pub const fn radii(&self) -> std::ops::RangeInclusive<u16> {
        self.radius[0]..=self.radius[1]
    }
}

/// The disc row rule's parameters, resolved and checked; field docs in [`format::DiscsFile`].
#[derive(Clone, Debug, PartialEq)]
pub struct DiscSpec {
    pub region: RegionSpec,
    pub rim: u8,
    pub fill: u8,
    pub rows: Vec<u16>,
    pub radii: Vec<u16>,
    pub rim_width: f32,
    pub sectors: u8,
    pub min_sectors: u8,
    pub fill_inset: u16,
    pub text_inset: u16,
    pub outside: [u16; 2],
    pub step: u16,
    pub candidate: DiscCandidate,
    pub min_fill: f32,
    pub min_quarter_fill: f32,
    pub outside_quarters: [bool; 4],
    pub max_outside_quarter: f32,
    pub max_outside: f32,
    pub cap: Option<DiscCap>,
    pub min_apart: u16,
    pub word_reach: u16,
    pub kinds: Vec<DiscKind>,
    /// A banner word's centre column times `[0]` plus `[1]` is its column on the disc grid.
    pub word_map: [f32; 2],
}

/// The most cells of one class inside a disc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscCap {
    pub class: u8,
    pub max_cells: u16,
}

/// A kind a disc takes from its colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiscKind {
    pub class: u8,
    pub min_cells: u16,
    pub event: EventKind,
}

/// The feed rule's parameters, resolved and checked; field docs in [`format::FeedFile`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FeedSpec {
    pub region: RegionSpec,
    pub class: u8,
    pub first_row: u16,
    pub pitch: u16,
    pub slots: u8,
    pub height: u16,
    pub bar: BarSpec,
    pub nose: NoseSpec,
    /// The marks, in the profile's order; the rest stays empty.
    pub marks: [Option<FeedMark>; MAX_FEED_MARKS],
    pub drift: u16,
    pub fire_ticks: u16,
    pub gap_ticks: u16,
    pub wait_ticks: u16,
    pub life_ticks: u16,
    pub confidence: u8,
    pub pair: TimeSpan,
    pub late: TimeSpan,
    pub list: Option<FeedList>,
}

/// Which slots hold a tile; field docs in [`format::ListFile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedList {
    pub class: u8,
    pub columns: [u16; 2],
    pub min_cells: u16,
}

impl FeedSpec {
    /// The first row of the tile in `slot`.
    pub const fn tile_top(&self, slot: u8) -> u16 {
        self.first_row + slot as u16 * self.pitch
    }
}

/// One mark of the feed; field docs in [`format::FeedMarkFile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedMark {
    pub event: EventKind,
    pub side: Side,
    pub columns: [u16; 2],
    pub badge: Option<Badge>,
}

/// The badge over a mark's nose; field docs in [`format::BadgeFile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Badge {
    pub class: u8,
    pub columns: [u16; 2],
    pub rows: [u16; 2],
    pub min_cells: u16,
}

/// The kinds a kill marker confirms (module doc, Event kinds by id): at most one per banner
/// action, held as the definitions the actions' events carry, so [`Confirmed::holds`] compares
/// addresses and never an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confirmed([Option<&'static EventDef>; MAX_ACTIONS]);

impl Confirmed {
    /// The kinds among `actions` that are `of` or count as it, each once, among `events`.
    fn of(of: &EventDef, actions: &[Action], events: &[&'static EventDef]) -> Self {
        let counts =
            |def: &EventDef| def.id == of.id || def.ancestors(events).any(|a| a.id == of.id);
        let mut found: Vec<&'static EventDef> = Vec::new();
        for def in actions.iter().map(|a| a.event.def()).filter(|def| counts(def)) {
            if !found.iter().any(|kept| std::ptr::eq(*kept, def)) {
                found.push(def);
            }
        }
        // The loader holds the actions to `MAX_ACTIONS`, so every kind found has a slot.
        let mut kinds = [None; MAX_ACTIONS];
        for (slot, def) in kinds.iter_mut().zip(found) {
            *slot = Some(def);
        }
        Self(kinds)
    }

    /// Whether the marker confirms an event of `kind`.
    pub fn holds(&self, kind: EventKind) -> bool {
        self.0.iter().flatten().any(|def| std::ptr::eq(*def, kind.def()))
    }

    fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }
}

/// The largest grid and the most actions, layouts and bands the buffers are sized for.
const MAX_GRID: u16 = 2048;
const MAX_ACTIONS: usize = 12;
const MAX_LAYOUTS: usize = 4;
const MAX_BANDS: u8 = 32;
/// The column counter of the rule keeps eight bit planes (`crate::banner`).
const MAX_COLUMN_MIN_CELLS: u8 = 8;
/// Dead-state checks at most: our own "a few", which keeps a profile at five regions, within the
/// eight of `bsp-gpu`'s region pass.
pub const MAX_DEAD_CHECKS: usize = 4;
/// The slots and the marks of a feed at most (`crate::feed` keeps a slot per bit of a `u16`).
pub const MAX_FEED_SLOTS: u8 = 16;
pub const MAX_FEED_MARKS: usize = 2;
/// The kill marker's grid at most, a side: the rule keeps the radii of an arm in one 64-bit
/// word (`crate::marker`).
pub const MAX_MARKER_GRID: u16 = 128;

impl Profile {
    /// Loads a profile from its files, `(file name, bytes)`, `manifest.json` among them, with
    /// the ids of its event kinds resolved against `events`, its game's declared kinds (module
    /// doc, Event kinds by id).
    pub fn from_files(
        files: &[(&str, &[u8])],
        events: &[&'static EventDef],
    ) -> Result<Self, ProfileError> {
        let read = |name: &str| {
            files
                .iter()
                .find(|(file, _)| *file == name)
                .map(|(_, bytes)| *bytes)
                .ok_or_else(|| ProfileError::MissingFile(name.to_owned()))
        };
        let manifest: Manifest = parse_json(MANIFEST_FILE, read(MANIFEST_FILE)?)?;
        check_listed(&manifest, files)?;
        let file: ProfileFile = parse_json(PROFILE_FILE, read(PROFILE_FILE)?)?;
        if manifest.game != file.game {
            return Err(invalid(format!(
                "the manifest is for {}, the profile for {}",
                manifest.game, file.game
            )));
        }
        check_classes(&file.classes)?;
        let counts =
            file.counts.as_ref().map(|c| counts::resolve(c, &file.classes, &read)).transpose()?;
        let fuse = Fuse::of(file.fusion, file.tally)?;
        let banner =
            file.banner.as_ref().map(|b| resolve_banner((&file, b), events, &read)).transpose()?;
        check_parts(&file, fuse.is_some())?;
        let actions = banner.as_ref().map_or(&[][..], |b| b.actions.as_slice());
        let dead = file.dead.as_ref().map(|d| resolve_dead(d, &file.classes)).transpose()?;
        let fire_ticks = fuse.as_ref().map_or(0, Fuse::fire_ticks);
        if dead.as_ref().is_some_and(|d| d.settle_ticks > fire_ticks) {
            return Err(invalid(
                "dead state: settle_ticks above the fusion's fire_ticks".to_owned(),
            ));
        }
        let marker = file
            .marker
            .as_ref()
            .map(|m| resolve_marker(m, &file.classes, (events, actions)))
            .transpose()?;
        if file.ring.is_some() && matches!(fuse, Some(Fuse::Tally(_))) {
            return Err(invalid("ring: only with a fusion, which its readings feed".to_owned()));
        }
        let ring =
            file.ring.as_ref().map(|r| resolve_ring(r, &file.classes, events)).transpose()?;
        let discs = resolve_discs(&file, banner.as_ref(), fuse.as_ref(), events)?;
        let feed =
            file.feed.as_ref().map(|f| resolve_feed(f, &file.classes, events)).transpose()?;
        let evaluated = manifest.evaluation.iter().flat_map(|evaluation| &evaluation.kinds);
        for score in evaluated {
            declared(events, &score.kind, "the manifest's evaluation")?;
        }
        let mut regions: Vec<RegionSpec> = banner.iter().map(|b| b.region).collect();
        regions.extend(dead.iter().flat_map(|d| d.checks.iter().map(|c| c.region)));
        regions.extend(marker.iter().map(|m| m.region));
        regions.extend(ring.iter().map(|r| r.region));
        regions.extend(discs.iter().map(|d| d.region));
        regions.extend(feed.iter().map(|f| f.region));
        regions.extend(counts.iter().map(|c| c.region));
        Ok(Self {
            game: GameId::new(&file.game),
            version: file.version,
            made_for: file.made_for,
            classes: file.classes,
            banner,
            dead,
            marker,
            ring,
            discs,
            feed,
            counts,
            fuse,
            manifest,
            regions,
        })
    }

    /// The shipped profile of `game` in the HUD language `language` (a `HudLanguage::code`; its
    /// first language when `None` or not shipped), checked to be made for that game and language.
    pub fn for_game(game: &Game, language: Option<&str>) -> Result<Self, ProfileError> {
        let hud = game.hud.as_ref().and_then(|hud| hud.language(language));
        let language = hud.ok_or_else(|| ProfileError::NoHud(game.name.to_owned()))?;
        let profile = Self::from_files(language.files, game.events)?;
        let made = (profile.game.as_str(), profile.made_for.language.as_str());
        if made != (game.id, language.code) {
            return Err(ProfileError::NotTheGames {
                expected: format!("{} hud/{}", game.id, language.code),
                found: format!("{} in {}", made.0, made.1),
            });
        }
        Ok(profile)
    }

    pub const fn game(&self) -> &GameId {
        &self.game
    }

    pub const fn version(&self) -> u32 {
        self.version
    }

    pub const fn made_for(&self) -> &MadeFor {
        &self.made_for
    }

    /// The colour classes, in the order of the planes of every region's `ClassMasks`.
    pub fn classes(&self) -> &[ColourClass] {
        &self.classes
    }

    /// The regions a frame is reduced to, in the order [`crate::Detector::tick`] expects their
    /// masks: the banner where the profile has one, then each dead-state check, then the kill
    /// marker, then the emblem ring, then the disc row, then the feed, then the counts.
    pub fn regions(&self) -> &[RegionSpec] {
        &self.regions
    }

    /// The banner rule's parameters; `None` for a profile without a banner.
    pub const fn banner(&self) -> Option<&BannerSpec> {
        self.banner.as_ref()
    }

    pub const fn dead(&self) -> Option<&DeadSpec> {
        self.dead.as_ref()
    }

    pub const fn marker(&self) -> Option<&MarkerSpec> {
        self.marker.as_ref()
    }

    pub const fn ring(&self) -> Option<&RingSpec> {
        self.ring.as_ref()
    }

    /// The disc row rule's parameters; `None` for a profile without one.
    pub const fn discs(&self) -> Option<&DiscSpec> {
        self.discs.as_ref()
    }

    pub const fn feed(&self) -> Option<&FeedSpec> {
        self.feed.as_ref()
    }

    /// The counts rule's parameters; `None` for a profile that reads no numbers.
    pub const fn counts(&self) -> Option<&CountsSpec> {
        self.counts.as_ref()
    }

    /// How the banner's or the ring's readings become events; `None` for a profile that only
    /// reads numbers.
    pub const fn fuse(&self) -> Option<&Fuse> {
        self.fuse.as_ref()
    }

    pub const fn manifest(&self) -> &Manifest {
        &self.manifest
    }
}

fn parse_json<T: serde::de::DeserializeOwned>(file: &str, bytes: &[u8]) -> Result<T, ProfileError> {
    serde_json::from_slice(bytes)
        .map_err(|source| ProfileError::Json { file: file.to_owned(), source })
}

/// Every file but the manifest is listed in it with its sha256, and every listed file is there.
fn check_listed(manifest: &Manifest, files: &[(&str, &[u8])]) -> Result<(), ProfileError> {
    for (name, bytes) in files.iter().filter(|(name, _)| *name != MANIFEST_FILE) {
        let expected =
            manifest.files.get(*name).ok_or_else(|| ProfileError::Unlisted((*name).to_owned()))?;
        if sha256_hex(bytes) != *expected {
            return Err(ProfileError::HashMismatch((*name).to_owned()));
        }
    }
    match manifest.files.keys().find(|listed| !files.iter().any(|(name, _)| name == listed)) {
        Some(missing) => Err(ProfileError::MissingFile(missing.clone())),
        None => Ok(()),
    }
}

fn invalid(reason: String) -> ProfileError {
    ProfileError::Invalid(reason)
}

/// A profile shows events, which its fuse turns into moments, or reads numbers alone.
fn check_parts(file: &ProfileFile, has_fuse: bool) -> Result<(), ProfileError> {
    let shows_events = file.banner.is_some() || file.ring.is_some();
    if shows_events && !has_fuse {
        return Err(invalid("a profile has either a `fusion` or a `tally`".to_owned()));
    }
    if !shows_events && (has_fuse || file.counts.is_none()) {
        return Err(invalid(
            "no banner: a profile without one reads its emblem ring through a fusion, or numbers \
             alone"
                .to_owned(),
        ));
    }
    Ok(())
}

/// The kind of `id` among `events`, the game's declared kinds, when it is a moment (module doc,
/// Event kinds by id); `what` names the place of the id in the profile for the refusal.
fn declared(events: &[&'static EventDef], id: &str, what: &str) -> Result<EventKind, ProfileError> {
    let def = find(events, id)
        .ok_or_else(|| invalid(format!("{what}: `{id}` is no kind its game declares")))?;
    if def.role != Role::Moment {
        return Err(invalid(format!(
            "{what}: `{id}` is a streak, counted from the moments and never an event of its own"
        )));
    }
    Ok(EventKind::of(def))
}

fn check_classes(classes: &[ColourClass]) -> Result<(), ProfileError> {
    if classes.is_empty() || classes.len() > MAX_CLASSES {
        return Err(invalid(format!("{} colour classes; 1 to {MAX_CLASSES} fit", classes.len())));
    }
    for (i, class) in classes.iter().enumerate() {
        // A contrast alone makes a class: text of any colour.
        let least = usize::from(class.contrast.is_none());
        if !(least..=MAX_CONSTRAINTS).contains(&class.constraints.len()) {
            return Err(invalid(format!(
                "class {} has {} constraints; {least} to {MAX_CONSTRAINTS} fit",
                class.name,
                class.constraints.len()
            )));
        }
        if let Some(contrast) = class.contrast.filter(|contrast| !contrast.in_bounds()) {
            let reason = format!("class {}: contrast out of range: {contrast:?}", class.name);
            return Err(invalid(reason));
        }
        if classes.iter().skip(i + 1).any(|other| other.name == class.name) {
            return Err(invalid(format!("class {} is defined twice", class.name)));
        }
    }
    Ok(())
}

fn class_index(classes: &[ColourClass], name: &str) -> Result<u8, ProfileError> {
    classes
        .iter()
        .position(|c| c.name == name)
        .and_then(|i| u8::try_from(i).ok())
        .ok_or_else(|| invalid(format!("no colour class named {name}")))
}

/// The indices of the classes `names`: one or more, each once.
fn class_list(
    classes: &[ColourClass],
    names: &[String],
    what: &str,
) -> Result<Vec<u8>, ProfileError> {
    let list = names.iter().map(|n| class_index(classes, n)).collect::<Result<Vec<_>, _>>()?;
    let distinct =
        list.iter().enumerate().all(|(i, class)| !list.iter().take(i).any(|c| c == class));
    if list.is_empty() || !distinct {
        return Err(invalid(format!("{what}: one or more distinct classes, not {names:?}")));
    }
    Ok(list)
}

fn range_ok(range: [u16; 2], limit: u16) -> bool {
    range[0] <= range[1] && range[1] <= limit
}

/// Inside the frame, with a grid the rules' buffers are sized for.
fn region_ok(r: &RegionSpec) -> bool {
    r.x >= 0.0
        && r.y >= 0.0
        && r.w > 0.0
        && r.h > 0.0
        && r.x + r.w <= 1.0
        && r.y + r.h <= 1.0
        && (1..=MAX_GRID).contains(&r.grid_w)
        && (1..=MAX_GRID).contains(&r.grid_h)
}

#[cfg(test)]
mod counts_tests;
#[cfg(test)]
mod feed_tests;
#[cfg(test)]
mod tag_tests;
#[cfg(test)]
mod tests;

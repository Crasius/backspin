//! What the window keeps across starts besides the settings (rule `desktop`): its placement, the
//! zoom, whether the frame statistics show, the library's filter with its game's sub-filters (its
//! search does not persist; a kept moment of a shape this build cannot read is no moment and never
//! fails the file, `ui_library::logic::moment`), the editor's volume and mute per kind of track,
//! the library's rail and how each game's clips are grouped, how wide the user made the panels, the
//! player's listening volume, mute and speed, the add-ons whose way of showing a part of the app
//! the user picked and the tab of each part, and the overlay page's backdrop per scope (never the
//! recorder's `settings.json`). One JSON file, `AppPaths::ui_state_file`, read once at start
//! through `bsp_store::json_file` (a damaged file gives the defaults and a line in the activity
//! log) and written on a worker whenever a kept value changed, though not while a button of the
//! mouse is held: a drag is one write. Each write carries its number and writes only while no newer
//! one has: changes in quick succession (a held Down on the listening volume) start writes that may
//! finish in any order, and the file keeps the newest. The window's placement counts once the
//! window rested for [`PLACEMENT_REST`] after a move or resize, and in the pass that closes it.

mod picks;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_i18n::t;
use bsp_store::json_file;
use serde::{Deserialize, Serialize};
use ui_base::platform::{PlacedWindow, WindowPlacement};
use ui_base::runtime::Spawner;
use ui_editor::{Editor, Playback, TrackLevel};
use ui_library::logic::filter::Filter;
use ui_library::{Choices, Library, Sources, Widths};
use ui_settings::Backdrops;
use ui_theme::theme::tokens;
use ui_theme::zoom::DEFAULT_UI_SCALE;
use ui_view::Pick;
use ui_view::looks::Chosen;

use picks::Picks;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "each is one thing the user left as it is")]
pub struct UiState {
    pub window: Option<WindowPlacement>,
    pub ui_scale: f32,
    pub frame_stats: bool,
    pub library: Filter,
    /// The editor's levels; they apply to the next clip's tracks.
    pub levels: Vec<TrackLevel>,
    /// The player's listening level and speed; they apply to every clip.
    pub playback: Playback,
    /// The library's details panel stays open across starts.
    pub details_open: bool,
    /// The library's rail with the add-ons' sections stands open (Ctrl+B).
    #[serde(alias = "collections_rail")]
    pub library_rail: bool,
    /// How wide the user made the rail and the details beside the wall, the settings' sidebar and
    /// the panel beside the player.
    pub library_widths: Widths,
    pub sidebar_width: f32,
    pub panel_width: f32,
    /// How the user wants each game's clips grouped, where they chose.
    pub grouping: Choices,
    /// The keys the user gave what add-ons do, the latest first (`super::host::keys`): the piece,
    /// and the key as the contract writes it, empty for none.
    pub addon_keys: Vec<(String, String)>,
    /// The look of an add-on the user picked for the app; `None` is Backspin's own.
    pub look: Option<Chosen>,
    /// The add-on's panel beside the player, by add-on and contribution; `None` is the details.
    pub player_panel: Option<(String, String)>,
    pub areas: Picks,
    /// Whose tab the user picked in each area and region with tabs ([`ui_view::Places::tabs`]).
    pub tabs: BTreeMap<String, String>,
    /// The overlay page's backdrop per scope (`ui_settings::Backdrops`): a view preference of the
    /// overlay editor, so it lives here and not in the settings.
    pub overlay_backdrops: Backdrops,
    /// Which of the pages of several games that are one to the user was open last, by the name they
    /// share: its add-on and contribution (`super::host::pages`).
    pub last_pages: BTreeMap<String, (String, String)>,
    /// The first start is through (`super::setup`). A file from before it says nothing, and
    /// its user needs none: only a new user has no file ([`Self::begin`]).
    ///
    /// The name in the file is not `setup_seen`: under that one 0.8 kept whether the pages of add-ons
    /// were through, and a user whose host never answered had it false for good.
    #[serde(rename = "first_start_seen")]
    pub setup_seen: bool,
    /// The first start set its values for the PC. One closed after that begins again and leaves
    /// them, and what the user made of them, alone.
    pub setup_took: bool,
    /// What the file says that nobody reads here goes back into it as it was: an add-on takes over
    /// at its first start what the app kept before it.
    #[serde(flatten)]
    pub others: serde_json::Map<String, serde_json::Value>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            window: None,
            ui_scale: DEFAULT_UI_SCALE,
            frame_stats: false,
            library: Filter::default(),
            levels: Vec::new(),
            playback: Playback::default(),
            details_open: false,
            library_rail: true,
            library_widths: Widths::default(),
            sidebar_width: tokens::SIDEBAR_WIDTH,
            panel_width: tokens::viewer::PANEL,
            grouping: Choices::default(),
            addon_keys: Vec::new(),
            look: None,
            player_panel: None,
            areas: Picks::default(),
            tabs: BTreeMap::new(),
            overlay_backdrops: Backdrops::default(),
            last_pages: BTreeMap::new(),
            setup_seen: true,
            setup_took: false,
            others: serde_json::Map::new(),
        }
    }
}

impl UiState {
    /// Makes this a new user's state, whose first start is still to come. It stays so on the disk
    /// until they are through, so a window closed before the end asks again.
    pub fn begin(&mut self) {
        self.setup_seen = false;
    }

    /// Whether `other` keeps something this state does not: the search is not kept, so typing
    /// in it writes nothing.
    pub fn differs(&self, other: &Self) -> bool {
        self.window != other.window
            || self.ui_scale.to_bits() != other.ui_scale.to_bits()
            || self.frame_stats != other.frame_stats
            || !self.library.same_kept(&other.library)
            || self.details_open != other.details_open
            || self.library_rail != other.library_rail
            || self.library_widths != other.library_widths
            || self.sidebar_width.to_bits() != other.sidebar_width.to_bits()
            || self.panel_width.to_bits() != other.panel_width.to_bits()
            || self.grouping != other.grouping
            || !same_levels(&self.levels, &other.levels)
            || !self.playback.same(other.playback)
            || self.addon_keys != other.addon_keys
            || self.look != other.look
            || self.player_panel != other.player_panel
            || self.areas != other.areas
            || self.tabs != other.tabs
            || self.overlay_backdrops != other.overlay_backdrops
            || self.last_pages != other.last_pages
            || self.setup_seen != other.setup_seen
            || self.setup_took != other.setup_took
    }

    /// Takes the editor's levels when the user changed one; allocates nothing otherwise.
    pub fn keep_levels(&mut self, levels: &[TrackLevel]) {
        if !same_levels(levels, &self.levels) {
            self.levels = levels.to_vec();
        }
    }

    /// Takes the panel beside the player: its width, and the add-on's the user opened there;
    /// allocates nothing while it is the same.
    pub fn keep_panel(&mut self, editor: &Editor) {
        self.panel_width = editor.panel_width();
        if self.player_panel.as_ref() != editor.panel() {
            self.player_panel = editor.panel().cloned();
        }
    }

    /// Takes what the user picked for the parts of the app, and their tabs; allocates nothing while
    /// it is the same.
    pub fn keep_areas(&mut self, picks: &[Pick], tabs: &BTreeMap<String, String>) {
        if self.areas.in_force != picks {
            self.areas.in_force = picks.to_vec();
        }
        if self.tabs != *tabs {
            self.tabs.clone_from(tabs);
        }
    }

    /// Takes the library's rail, the panels' widths and the grouping of its games when the user
    /// changed them; allocates nothing otherwise.
    pub fn keep_library(&mut self, library: &Library) {
        self.library_rail = library.is_rail_open();
        self.library_widths = library.widths();
        if self.grouping != *library.grouping() {
            self.grouping.clone_from(library.grouping());
        }
    }

    /// The library on `sources` as this state left it: its filter, its details panel, its
    /// rail and the grouping of its games.
    pub fn library(&self, sources: Sources) -> Library {
        Library::new(sources, self.library.clone())
            .with_details_open(self.details_open)
            .with_rail(self.library_rail)
            .with_widths(self.library_widths)
            .with_grouping(self.grouping.clone())
    }
}

fn same_levels(a: &[TrackLevel], b: &[TrackLevel]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_level(*a, *b))
}

/// Equal levels, the volume compared bit for bit like the zoom.
fn same_level(a: TrackLevel, b: TrackLevel) -> bool {
    a.kind == b.kind && a.muted == b.muted && a.volume.to_bits() == b.volume.to_bits()
}

/// Seconds without a further move or resize before the placement is kept.
const PLACEMENT_REST: f64 = 0.5;

/// What the window looked like last pass, as egui reports it; only compared for changes.
#[derive(Clone, Copy, PartialEq)]
struct Seen {
    outer: Option<egui::Rect>,
    is_maximized: Option<bool>,
    is_minimized: Option<bool>,
}

/// Finishes the window's restore after its first show (a maximize that never activates it,
/// [`PlacedWindow::finish_restore`]), then reads the window's placement once it rested after a
/// move or a resize, and when it closes.
pub struct WindowWatch {
    /// `None` without a real window (tests).
    window: Option<PlacedWindow>,
    seen: Option<Seen>,
    /// Input time of the last move or resize not read yet.
    changed_at: Option<f64>,
}

impl WindowWatch {
    pub fn new(window: Option<PlacedWindow>) -> Self {
        Self { window, seen: None, changed_at: None }
    }

    /// Whether the window is on screen as it was restored ([`PlacedWindow::is_up`]).
    pub fn is_up(&self) -> bool {
        self.window.as_ref().is_none_or(PlacedWindow::is_up)
    }

    /// Once per drawn pass: the restore's last step while it is due, then the placement to keep,
    /// when it is due.
    pub fn watch(&mut self, ctx: &egui::Context) -> Option<WindowPlacement> {
        if let Some(window) = &self.window {
            window.finish_restore(ctx);
        }
        let (seen, is_closing, now) = ctx.input(|input| {
            let viewport = input.viewport();
            let seen = Seen {
                outer: viewport.outer_rect,
                is_maximized: viewport.maximized,
                is_minimized: viewport.minimized,
            };
            (seen, viewport.close_requested(), input.time)
        });
        // The first pass is the baseline: the restored placement, nothing to keep yet.
        if self.seen.replace(seen).is_some_and(|previous| previous != seen) {
            self.changed_at = Some(now);
        }
        let is_due = match self.changed_at {
            _ if is_closing => true,
            Some(changed_at) if now - changed_at >= PLACEMENT_REST => true,
            Some(changed_at) => {
                ctx.request_repaint_after_secs(ui_theme::narrow(
                    PLACEMENT_REST - (now - changed_at),
                ));
                false
            }
            None => false,
        };
        if !is_due {
            return None;
        }
        self.changed_at = None;
        self.window.as_ref().and_then(PlacedWindow::read)
    }
}

/// Writes the UI state to its file on a worker; the exit waits for the last write.
pub struct StateFile {
    path: PathBuf,
    saved: UiState,
    /// The number of the last write started.
    started: u64,
    /// The number of the newest write on disk; held while a write runs, so writes never overlap.
    written: Arc<Mutex<u64>>,
}

impl StateFile {
    pub fn new(path: PathBuf, loaded: UiState) -> Self {
        Self { path, saved: loaded, started: 0, written: Arc::new(Mutex::new(0)) }
    }

    /// Writes `state` when it differs from what was written last. A failed write is retried with
    /// the next change; the settings' activity log does not hear of it, nothing is lost but a
    /// window position.
    pub fn save(&mut self, spawner: &Spawner, state: &UiState) {
        if !self.saved.differs(state) {
            return;
        }
        let mut kept = state.clone();
        kept.library.search.clear();
        self.saved.clone_from(&kept);
        self.started += 1;
        let (path, number, written) = (self.path.clone(), self.started, Arc::clone(&self.written));
        spawner.spawn_kept(move || write(&path, &kept, (number, &written)));
    }
}

/// Writes `state` as write `number` unless a newer write is on disk already.
fn write(path: &Path, state: &UiState, (number, written): (u64, &Mutex<u64>)) {
    let mut newest = written.lock().unwrap_or_else(PoisonError::into_inner);
    // A failed write leaves the number, so the next change writes again.
    if number > *newest && json_file::save_json(path, state).is_ok() {
        *newest = number;
    }
}

/// The activity log's words for a UI state file that could not be read.
pub fn state_note(note: &json_file::LoadNote) -> String {
    match note {
        json_file::LoadNote::Unreadable { error, .. } => {
            t!("layout.unread", error)
        }
        json_file::LoadNote::Corrupt { .. } => t!("layout.damaged").to_owned(),
        json_file::LoadNote::Repaired { .. } => t!("layout.repaired").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::AudioTrackKind;
    use ui_editor::{Playback, TrackLevel};
    use ui_player::Speed;

    use std::sync::Mutex;

    use bsp_store::json_file;

    use super::{UiState, write};
    use crate::app::parts::Parts;
    use crate::app::walkthrough::World;

    #[test]
    fn a_write_that_finishes_after_a_newer_one_leaves_the_newer_state_in_the_file() {
        let world = World::new("ui-state-order");
        let file = world.scratch.paths().ui_state_file();
        let state = |volume| {
            let mut state = UiState::default();
            state.playback.volume = volume;
            state
        };
        let written = Mutex::new(0);
        write(&file, &state(0.5), (2, &written));
        write(&file, &state(0.9), (1, &written));
        let kept = || json_file::load_json::<UiState>(&file).value.playback.volume.to_bits();
        assert_eq!(kept(), 0.5_f32.to_bits(), "the older write is dropped");
        write(&file, &state(0.25), (3, &written));
        assert_eq!(kept(), 0.25_f32.to_bits(), "a newer one writes");
    }

    /// Regression: the file written when the window closed on the first question counted as an
    /// answer, and it never came again.
    #[test]
    fn who_closes_the_window_before_the_first_start_is_through_is_asked_again() {
        let world = World::new("ui-state-first");
        let is_asked = || !Parts::for_user(world.scratch.paths()).ui_state.value.setup_seen;
        let file = world.scratch.paths().ui_state_file();
        assert!(is_asked(), "a new user");
        let closed = UiState { setup_seen: false, ..UiState::default() };
        write(&file, &closed, (1, &Mutex::new(0)));
        assert!(is_asked(), "the window was closed on the question");
        std::fs::write(&file, "{}").unwrap();
        assert!(!is_asked(), "a user from before there was a question");
        std::fs::write(&file, r#"{"setup_seen":false}"#).unwrap();
        assert!(!is_asked(), "a user of 0.8 whose add-ons never answered");
    }

    #[test]
    fn who_has_settings_but_no_state_file_is_no_new_user() {
        let world = World::new("ui-state-lost");
        world.write_settings(&bsp_model::settings::Settings::default());
        let parts = Parts::for_user(world.scratch.paths());
        assert!(!world.scratch.paths().ui_state_file().exists() && parts.ui_state.value.setup_seen);
    }

    #[test]
    fn the_search_is_not_kept_and_the_favourites_scope_zoom_and_window_are() {
        let saved = UiState::default();
        let mut typed = saved.clone();
        typed.library.search = "mirage".to_owned();
        assert!(!saved.differs(&typed), "typing a search writes nothing");
        let mut changes = Vec::new();
        let mut scope = saved.clone();
        scope.library.favourites = true;
        changes.push(scope);
        let mut zoom = saved.clone();
        zoom.ui_scale = 1.25;
        changes.push(zoom);
        let mut stats = saved.clone();
        stats.frame_stats = true;
        changes.push(stats);
        let mut areas = saved.clone();
        areas.areas.in_force.push(ui_view::Pick::default());
        changes.push(areas);
        for change in changes {
            assert!(saved.differs(&change), "{change:?}");
        }
    }

    /// The name the rail had before add-ons had sections in it.
    #[test]
    fn a_rail_that_was_closed_before_the_add_ons_stays_closed() {
        let state: UiState = serde_json::from_str(r#"{"collections_rail": false}"#).unwrap();
        assert!(!state.library_rail);
    }

    #[test]
    fn a_closed_rail_and_the_grouping_of_a_game_come_back_at_the_next_start() {
        let world = World::new("ui-state-wall");
        let file = world.scratch.paths().ui_state_file();
        let sources = || {
            let parts = world.parts();
            ui_library::Sources {
                paths: parts.paths,
                library: parts.library,
                clock: parts.clock,
                utc_offset_minutes: parts.utc_offset_minutes,
                pictures: parts.pictures,
                writes: parts.writes,
            }
        };
        let library = UiState::default().library(sources()).with_rail(false).with_grouping(
            ui_library::Choices(
                [("cs2".to_owned(), "matches/wall-by-match-cs2".to_owned())].into(),
            ),
        );
        let mut state = UiState::default();
        state.keep_library(&library);
        assert!(UiState::default().differs(&state));
        write(&file, &state, (1, &Mutex::new(0)));
        let again = json_file::load_json::<UiState>(&file).value.library(sources());
        assert!(!again.is_rail_open());
        assert_eq!(again.grouping(), library.grouping());
    }

    #[test]
    fn a_game_a_tag_and_a_sub_filter_alone_are_each_a_change_to_write() {
        use bsp_model::clip::{ClipKind, Facet, FacetKind};
        use bsp_model::game::GameId;
        use ui_library::logic::filter::Pick;

        let mut saved = UiState::default();
        saved.library.pick(Pick::Game(GameId::new("cs2")));
        assert!(UiState::default().differs(&saved), "a game");
        let map = Facet { kind: FacetKind::Map, value: "de_nuke".to_owned() };
        for pick in [Pick::Facet(map), Pick::SavedAs(ClipKind::Auto), Pick::Tag("funny".to_owned())]
        {
            let mut narrowed = saved.clone();
            narrowed.library.pick(pick.clone());
            assert!(saved.differs(&narrowed), "{pick:?}");
        }
    }

    /// The file of a build before a clip's markers described themselves: the library narrowed
    /// to Counter-Strike 2 on `de_nuke`, triples, auto clips. `{"kills":3}` is how that build
    /// kept a multi-kill of three.
    const BEFORE_KINDS: &str = r#"{
        "window": {"x": 120, "y": 80, "width": 1600, "height": 900, "is_maximized": true},
        "ui_scale": 1.25,
        "frame_stats": true,
        "library": {
            "favourites": true, "game": "cs2", "tag": "scrim", "place": null,
            "sub": {
                "facets": [{"kind": "map", "value": "de_nuke"}],
                "moment": {"kills": 3},
                "saved_as": "auto"
            }
        },
        "levels": [
            {"kind": "game", "volume": 0.8, "muted": false},
            {"kind": "microphone", "volume": 0.55, "muted": true}
        ],
        "playback": {"volume": 0.4, "muted": true, "speed": 150, "snap": false, "loops": true},
        "details_open": true,
        "overlay_backdrops": [],
        "without_sub_collections": ["01J9ZQK3M7Y8W2X4V6B8N0C1D2"]
    }"#;

    /// The filter's moment changed its stored shape. A file that did not decode would give the
    /// defaults, and the window's placement, the zoom and the volumes with it.
    #[test]
    fn a_file_with_the_old_multi_kill_filter_keeps_its_window_zoom_volumes_and_filter() {
        use bsp_model::clip::{ClipKind, Facet, FacetKind};
        use bsp_model::game::GameId;
        use ui_base::platform::WindowPlacement;
        use ui_library::logic::filter::{Field, Pick};
        use ui_library::logic::moment::Moment;

        let world = World::new("ui-state-before-kinds");
        let file = world.scratch.paths().ui_state_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let load = |text: &str| -> UiState {
            std::fs::write(&file, text).unwrap();
            json_file::load_json::<UiState>(&file).value
        };
        let triple = Moment { kind: "multi_kill".to_owned(), value: Some(3) };
        let mut expected = UiState {
            window: Some(WindowPlacement {
                x: 120,
                y: 80,
                width: 1600,
                height: 900,
                is_maximized: true,
            }),
            ui_scale: 1.25,
            frame_stats: true,
            levels: vec![
                TrackLevel { kind: AudioTrackKind::Game, volume: 0.8, muted: false },
                TrackLevel { kind: AudioTrackKind::Microphone, volume: 0.55, muted: true },
            ],
            playback: Playback {
                volume: 0.4,
                muted: true,
                speed: Speed::ALL[5],
                snap: false,
                loops: true,
            },
            details_open: true,
            ..UiState::default()
        };
        expected.library.favourites = true;
        let map = Facet { kind: FacetKind::Map, value: "de_nuke".to_owned() };
        for pick in [
            Pick::Game(GameId::new("cs2")),
            Pick::Facet(map),
            Pick::Moment(triple),
            Pick::SavedAs(ClipKind::Auto),
            Pick::Tag("scrim".to_owned()),
        ] {
            expected.library.pick(pick);
        }
        // Nobody here reads this one; it stays for the add-on that has the collections.
        let subs = serde_json::json!(["01J9ZQK3M7Y8W2X4V6B8N0C1D2"]);
        expected.others.insert("without_sub_collections".to_owned(), subs);
        let read = load(BEFORE_KINDS);
        assert_eq!(read, expected, "everything the old file kept, its multi-kill filter too");
        // Written again, it holds the moment in today's shape and reads the same.
        json_file::save_json(&file, &read).unwrap();
        let written = std::fs::read_to_string(&file).unwrap();
        assert!(written.contains(r#""kind": "multi_kill""#), "{written}");
        assert_eq!(json_file::load_json::<UiState>(&file).value, expected);
        // A moment no build reads is no moment; the rest of the file stays.
        let odd = load(&BEFORE_KINDS.replace(r#"{"kills": 3}"#, r#"{"streak": "ace"}"#));
        expected.library.drop_field(Field::Moment);
        assert_eq!(odd, expected, "the window, the zoom, the volumes and the other filters");
    }

    #[test]
    fn the_listening_level_speed_snap_and_loop_are_kept_and_an_unlisted_speed_reads_as_the_nearest()
    {
        let saved = UiState::default();
        let mut state = saved.clone();
        state.playback =
            Playback { volume: 0.4, muted: true, speed: Speed::ALL[5], snap: false, loops: true };
        assert!(saved.differs(&state), "a changed level, speed, snap or loop is written");
        let looping =
            UiState { playback: Playback { loops: true, ..saved.playback }, ..saved.clone() };
        assert!(saved.differs(&looping), "Trim's Loop is written");
        let json = r#"{"playback":{"volume":3,"speed":110}}"#;
        let odd: UiState = serde_json::from_str(json).unwrap();
        let expected =
            Playback { volume: 1.0, muted: false, speed: Speed::NORMAL, snap: true, loops: false };
        assert_eq!(odd.playback, expected, "the nearest ends and speed, snap on, loop off");
    }

    #[test]
    fn the_editors_levels_are_kept_and_a_volume_out_of_range_reads_as_its_nearest_end() {
        let mic = TrackLevel { kind: AudioTrackKind::Microphone, volume: 0.25, muted: true };
        let saved = UiState::default();
        let mut state = saved.clone();
        state.keep_levels(&[mic]);
        assert!(saved.differs(&state), "a changed level is written");
        let written = state.clone();
        state.keep_levels(&[mic]);
        assert!(!written.differs(&state), "the same level writes nothing");
        let json = r#"{"levels":[{"kind":"game","volume":7.5,"muted":false},
            {"kind":"microphone","volume":-2,"muted":false}]}"#;
        let damaged: UiState = serde_json::from_str(json).unwrap();
        let volumes: Vec<f32> = damaged.levels.iter().map(|level| level.volume).collect();
        assert_eq!(volumes, [1.0, 0.0], "the nearest end");
    }
}

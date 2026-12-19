//! The overlay page's backdrop: what stands behind the parts, per scope (all games, each game), and
//! the rules of the clip list and the frame strip. Pure; `crate::ui::bind::backdrop` draws and
//! decodes.
//!
//! - **The library** reaches the page as [`LibraryClip`]s (`SettingsPage::set_clips`): the app
//!   hands over what its library holds, newest first or not; the picker lists only the clips
//!   whose video is on this PC, newest first ([`listed`]).
//! - **Three named sources** ([`Source`]): the scope's default, the drawn sample scene, or a
//!   frame of a clip. The default is the sample scene for all games and the game's newest clip
//!   on its page; on the page of all games the two are one source. Choosing the default leaves
//!   no entry ([`Backdrops::set`] with [`Choice::Default`]), so the default comes back.
//! - **The choice** is a view preference of the editor, not part of the overlay
//!   ([`Backdrops`]): the app keeps it in its UI state file beside the library's filter
//!   (`bsp-app`'s `ui_state`), never in `settings.json`, so the recorder never reads it and a
//!   clip's overlay never changes with it.
//! - **A missing clip** (deleted, moved off this PC) gives the scope's default: the sample scene
//!   for all games, the game's newest still on its page ([`resolve`]). Nothing says so: the
//!   picture just shows the default, and the next pick replaces the choice.
//! - **The strip** maps its width to the clip's length ([`at_of`], [`fraction_of`]); an arrow
//!   steps by [`STEP`] ([`stepped`]). The last time asked is [`END_MARGIN`] before the clip's
//!   end, so the exact frame is one the file holds.

use std::path::PathBuf;

use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use serde::{Deserialize, Serialize};

/// An arrow key moves the playhead this far (ours: a second, a few steps cross a fight).
pub const STEP: TimeSpan = TimeSpan::from_secs(1);
/// The latest frame asked for lies this far before the clip's end (ours: under one frame at
/// 20 fps, so the decoder always has the frame).
pub const END_MARGIN: TimeSpan = TimeSpan::from_millis(50);

/// A clip of the library as the picker shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryClip {
    pub id: ClipId,
    pub game: GameId,
    /// The game's name as the clip saved it.
    pub game_name: String,
    /// The title the library shows (`ui_library::logic::words::title`).
    pub title: String,
    pub created: WallTime,
    pub duration: TimeSpan,
    /// The video file; its picture lies beside it (`bsp_store::library::picture::picture_path`).
    pub video: PathBuf,
    /// Whether the video is on this PC; a clip only on a copy is not offered.
    pub is_here: bool,
}

/// What stands behind the parts of one scope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chosen {
    /// `None` is the overlay for all games.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<GameId>,
    /// The clip whose frame shows; `None` is the drawn sample scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<ClipId>,
    /// The frame's time from the clip's first frame.
    #[serde(default)]
    pub at: TimeSpan,
}

/// The backdrop chosen per scope (module doc, The choice); a scope without an entry shows its
/// default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Backdrops(Vec<Chosen>);

impl Backdrops {
    /// The choice for `game`'s scope (`None`: all games).
    pub fn get(&self, game: Option<&GameId>) -> Option<&Chosen> {
        self.0.iter().find(|chosen| chosen.game.as_ref() == game)
    }

    /// Makes `choice` the backdrop of `game`'s scope (module doc, Three named sources): the
    /// default leaves no entry, and so does the sample scene for all games, which is their
    /// default.
    pub fn set(&mut self, game: Option<&GameId>, choice: Choice) {
        self.0.retain(|chosen| chosen.game.as_ref() != game);
        let (clip, at) = match choice {
            Choice::Default => return,
            Choice::Scene if game.is_none() => return,
            Choice::Scene => (None, TimeSpan::ZERO),
            Choice::Frame { clip, at } => (Some(clip), at),
        };
        self.0.push(Chosen { game: game.cloned(), clip, at });
    }
}

/// A source the user can choose (module doc, Three named sources).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The scope's default: the sample scene for all games, the newest clip on a game's page.
    Default,
    Scene,
    Frame,
}

impl Source {
    /// The sources `game`'s scope offers, in the list's order: the default first; on the page of
    /// all games the sample scene is the default.
    pub fn offered(game: Option<&GameId>) -> &'static [Self] {
        if game.is_some() {
            &[Self::Default, Self::Scene, Self::Frame]
        } else {
            &[Self::Default, Self::Frame]
        }
    }

    /// What the source is called in `game`'s scope.
    pub fn name(self, game: Option<&GameId>) -> &'static str {
        match self {
            Self::Default if game.is_some() => NEWEST,
            Self::Default | Self::Scene => SCENE,
            Self::Frame => FRAME,
        }
    }
}

/// The sources' names.
pub const NEWEST: &str = "Newest clip";
pub const SCENE: &str = "Sample scene";
pub const FRAME: &str = "A frame of a clip";

/// What the user sets a scope's backdrop to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Default,
    Scene,
    Frame { clip: ClipId, at: TimeSpan },
}

/// The source `game`'s scope shows with `chosen` among `clips`: a chosen clip that is gone shows
/// the default, and the list marks the default (module doc, A missing clip).
pub fn source(clips: &[LibraryClip], game: Option<&GameId>, chosen: Option<&Chosen>) -> Source {
    match resolve(clips, game, chosen) {
        Shown::Frame { .. } => Source::Frame,
        Shown::Scene if game.is_some() => Source::Scene,
        Shown::Scene | Shown::Newest => Source::Default,
    }
}

/// What the picture of a scope shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// The drawn sample scene.
    Scene,
    /// The game's newest still (its page's default).
    Newest,
    /// The frame at `at` of the clip at this index of the list.
    Frame { clip: usize, at: TimeSpan },
}

/// What `game`'s scope shows with `chosen` among `clips` (module doc, A missing clip).
pub fn resolve(clips: &[LibraryClip], game: Option<&GameId>, chosen: Option<&Chosen>) -> Shown {
    let default = if game.is_some() { Shown::Newest } else { Shown::Scene };
    let Some(chosen) = chosen else { return default };
    let Some(id) = chosen.clip else { return Shown::Scene };
    match clips.iter().position(|clip| clip.id == id && clip.is_here) {
        Some(index) => Shown::Frame { clip: index, at: clamped(chosen.at, clips[index].duration) },
        None => default,
    }
}

/// The clips the picker lists under the game filter `filter` (`None`: every game): those on
/// this PC, newest first, as indexes of `clips`.
pub fn listed(clips: &[LibraryClip], filter: Option<&GameId>) -> Vec<usize> {
    let mut listed: Vec<usize> = (0..clips.len())
        .filter(|&index| {
            let clip = &clips[index];
            clip.is_here && filter.is_none_or(|game| clip.game == *game)
        })
        .collect();
    listed.sort_by_key(|&index| std::cmp::Reverse(clips[index].created));
    listed
}

/// The games among the clips on this PC, by their names: the picker's filter chips.
pub fn games(clips: &[LibraryClip]) -> Vec<(GameId, String)> {
    let mut games: Vec<(GameId, String)> = Vec::new();
    for clip in clips.iter().filter(|clip| clip.is_here) {
        if !games.iter().any(|(game, _)| *game == clip.game) {
            games.push((clip.game.clone(), clip.game_name.clone()));
        }
    }
    games.sort_by_cached_key(|(_, name)| name.to_lowercase());
    games
}

/// The latest time a frame is asked for in a clip of `duration` (module doc, The strip).
pub fn last(duration: TimeSpan) -> TimeSpan {
    TimeSpan::from_hns((duration.as_hns() - END_MARGIN.as_hns()).max(0))
}

/// `at` within the clip.
pub fn clamped(at: TimeSpan, duration: TimeSpan) -> TimeSpan {
    TimeSpan::from_hns(at.as_hns().clamp(0, last(duration).as_hns()))
}

/// The time at `fraction` (0 at the strip's left, 1 at its right) of a clip of `duration`.
pub fn at_of(fraction: f32, duration: TimeSpan) -> TimeSpan {
    let share = f64::from(fraction.clamp(0.0, 1.0));
    clamped(TimeSpan::from_secs_f64(duration.as_secs_f64() * share), duration)
}

/// Where `at` stands across the strip of a clip of `duration`.
pub fn fraction_of(at: TimeSpan, duration: TimeSpan) -> f32 {
    if duration.as_hns() <= 0 {
        return 0.0;
    }
    ui_theme::narrow((at.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0))
}

/// `at` moved by `steps` arrow presses, within the clip.
pub fn stepped(at: TimeSpan, steps: i64, duration: TimeSpan) -> TimeSpan {
    clamped(TimeSpan::from_hns(at.as_hns() + STEP.as_hns() * steps), duration)
}

/// The strip's cell times: the middle of each of `count` equal parts of the clip.
pub fn cell_times(duration: TimeSpan, count: usize) -> Vec<TimeSpan> {
    let count_i = i64::try_from(count.max(1)).unwrap_or(1);
    (0..count_i)
        .map(|index| {
            clamped(
                TimeSpan::from_hns(duration.as_hns() * (2 * index + 1) / (2 * count_i)),
                duration,
            )
        })
        .collect()
}

/// The frame a newly picked clip opens at: the one the scope keeps for it, else a third into it
/// (where the library's picture of a clip without events stands).
pub fn opening(clip: &LibraryClip, chosen: Option<&Chosen>) -> TimeSpan {
    match chosen {
        Some(chosen) if chosen.clip == Some(clip.id) => clamped(chosen.at, clip.duration),
        _ => clamped(TimeSpan::from_hns(clip.duration.as_hns() / 3), clip.duration),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(id: u128, game: &str, made: i64, is_here: bool) -> LibraryClip {
        LibraryClip {
            id: ClipId::from_u128(id),
            game: GameId::new(game),
            game_name: game.to_uppercase(),
            title: format!("Clip {id}"),
            created: WallTime::from_unix_millis(made),
            duration: TimeSpan::from_secs(30),
            video: PathBuf::from(format!("{id}.mp4")),
            is_here,
        }
    }

    fn library() -> Vec<LibraryClip> {
        vec![
            clip(1, "cs2", 1_000, true),
            clip(2, "the-finals", 3_000, true),
            clip(3, "cs2", 2_000, true),
            clip(4, "cs2", 4_000, false),
        ]
    }

    /// A game's filter lists only its clips on this PC, newest first; without it every game's.
    #[test]
    fn the_game_filter_lists_its_clips_newest_first_and_its_removal_lists_all() {
        let clips = library();
        assert_eq!(listed(&clips, Some(&GameId::new("cs2"))), [2, 0], "cs2, newest first");
        assert_eq!(listed(&clips, None), [1, 2, 0], "the filter removed: all here");
        assert_eq!(listed(&clips, Some(&GameId::new("valorant"))), Vec::<usize>::new());
        let names: Vec<String> = games(&clips).into_iter().map(|(_, name)| name).collect();
        assert_eq!(names, ["CS2", "THE-FINALS"]);
    }

    /// Each scope keeps its own choice, and it comes back through JSON as it was.
    #[test]
    fn the_choice_round_trips_per_scope() {
        let cs2 = GameId::new("cs2");
        let frame = |id: u128, at: TimeSpan| Choice::Frame { clip: ClipId::from_u128(id), at };
        let mut backdrops = Backdrops::default();
        backdrops.set(None, frame(2, TimeSpan::from_secs(4)));
        backdrops.set(Some(&cs2), frame(3, TimeSpan::from_millis(12_500)));
        backdrops.set(Some(&cs2), frame(1, TimeSpan::from_secs(7)));
        let json = serde_json::to_string(&backdrops).unwrap();
        let read: Backdrops = serde_json::from_str(&json).unwrap();
        assert_eq!(read, backdrops, "{json}");
        assert_eq!(read.get(None).and_then(|chosen| chosen.clip), Some(ClipId::from_u128(2)));
        let game = read.get(Some(&cs2)).unwrap();
        assert_eq!((game.clip, game.at), (Some(ClipId::from_u128(1)), TimeSpan::from_secs(7)));
        // The sample scene for all games is their default: no entry; for a game it is kept.
        let mut scene = read.clone();
        scene.set(None, Choice::Scene);
        scene.set(Some(&cs2), Choice::Scene);
        assert!(scene.get(None).is_none());
        assert_eq!(scene.get(Some(&cs2)).map(|chosen| chosen.clip), Some(None));
    }

    /// Each source resolves to what it names and comes back through JSON per scope; the default
    /// comes back on a game's page after the sample scene.
    #[test]
    fn the_sources_resolve_and_round_trip_per_scope_and_the_default_comes_back() {
        let clips = library();
        let cs2 = GameId::new("cs2");
        let at = TimeSpan::from_secs(5);
        let frame = Choice::Frame { clip: ClipId::from_u128(3), at };
        for game in [None, Some(&cs2)] {
            for choice in [Choice::Default, Choice::Scene, frame] {
                let mut backdrops = Backdrops::default();
                backdrops.set(game, choice);
                let json = serde_json::to_string(&backdrops).unwrap();
                let read: Backdrops = serde_json::from_str(&json).unwrap();
                assert_eq!(read, backdrops, "{json}");
                let expected = match (choice, game) {
                    (Choice::Default, _) | (Choice::Scene, None) => Source::Default,
                    (Choice::Scene, Some(_)) => Source::Scene,
                    (Choice::Frame { .. }, _) => Source::Frame,
                };
                let shown = source(&clips, game, read.get(game));
                assert_eq!(shown, expected, "{choice:?} for {game:?}");
                assert!(Source::offered(game).contains(&shown));
                if choice == frame {
                    let resolved = resolve(&clips, game, read.get(game));
                    assert_eq!(resolved, Shown::Frame { clip: 2, at });
                }
            }
        }
        let mut backdrops = Backdrops::default();
        backdrops.set(Some(&cs2), Choice::Scene);
        backdrops.set(Some(&cs2), Choice::Default);
        assert!(backdrops.get(Some(&cs2)).is_none(), "no entry: the default");
        assert_eq!(resolve(&clips, Some(&cs2), backdrops.get(Some(&cs2))), Shown::Newest);
        assert_eq!(Source::Default.name(Some(&cs2)), NEWEST);
        assert_eq!(Source::Default.name(None), SCENE);
        assert_eq!(Source::offered(None), [Source::Default, Source::Frame]);
    }

    /// A choice whose clip is gone, or only on a copy, shows the scope's default.
    #[test]
    fn a_missing_clip_falls_back_to_the_default() {
        let clips = library();
        let cs2 = GameId::new("cs2");
        let gone = Chosen { game: None, clip: Some(ClipId::from_u128(9)), at: TimeSpan::ZERO };
        assert_eq!(resolve(&clips, None, Some(&gone)), Shown::Scene);
        assert_eq!(resolve(&clips, Some(&cs2), Some(&gone)), Shown::Newest);
        let away = Chosen { clip: Some(ClipId::from_u128(4)), ..gone.clone() };
        assert_eq!(resolve(&clips, Some(&cs2), Some(&away)), Shown::Newest, "only on a copy");
        assert_eq!(resolve(&clips, Some(&cs2), None), Shown::Newest);
        let late = Chosen { clip: Some(ClipId::from_u128(3)), at: TimeSpan::from_secs(99), ..gone };
        let at = last(TimeSpan::from_secs(30));
        assert_eq!(resolve(&clips, None, Some(&late)), Shown::Frame { clip: 2, at });
        let scene = Chosen { game: Some(cs2.clone()), clip: None, at: TimeSpan::ZERO };
        assert_eq!(resolve(&clips, Some(&cs2), Some(&scene)), Shown::Scene);
    }

    /// The strip's width is the clip's length: its middle is the clip's middle, its ends stay
    /// inside the clip, and an arrow steps a second.
    #[test]
    fn a_scrub_position_maps_to_its_frame_time() {
        let duration = TimeSpan::from_secs(30);
        assert_eq!(at_of(0.5, duration), TimeSpan::from_secs(15));
        assert_eq!(at_of(0.0, duration), TimeSpan::ZERO);
        assert_eq!(at_of(1.0, duration), last(duration), "the end stays inside the clip");
        assert_eq!(at_of(7.0, duration), last(duration));
        assert!((fraction_of(TimeSpan::from_secs(15), duration) - 0.5).abs() < 1e-6);
        assert!((fraction_of(at_of(0.25, duration), duration) - 0.25).abs() < 1e-4);
        assert_eq!(fraction_of(TimeSpan::from_secs(3), TimeSpan::ZERO), 0.0);
        let at = TimeSpan::from_secs(15);
        assert_eq!(stepped(at, 1, duration), TimeSpan::from_secs(16));
        assert_eq!(stepped(at, -20, duration), TimeSpan::ZERO);
        assert_eq!(stepped(at, 20, duration), last(duration));
        let cells = cell_times(duration, 4);
        let secs: Vec<f64> = cells.iter().map(|cell| cell.as_secs_f64()).collect();
        assert_eq!(secs, [3.75, 11.25, 18.75, 26.25]);
    }
}

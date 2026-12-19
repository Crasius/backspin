//! Split into clips: a long recording cut into the clips its game's auto clip rules make of it,
//! beside it, as if auto clips had run instead of the recording (its events are markers of it).
//!
//! - **The plan** ([`plans`]) reads the recording's markers whose kinds its game still declares as
//!   events on the recording's own clock and asks `bsp_policy::split` for the parts, with the
//!   user's auto clip settings and the game's replay buffer length (no clip is longer than a live
//!   one could be), with the round states of the recording's course, so a game with rounds is cut
//!   by round as live; a recording made before it kept them is cut at its round wins (the game's
//!   `round_ends`). Each part becomes a trimmed save's plan (`ExportPlan::part`): an auto clip
//!   named by its events and its own moment of the recording, created when it is cut. Why now:
//!   retention's age limit reads `created`, so clips of an old recording dated back to it would go
//!   at once, and for good.
//! - **The cut** runs on a thread of its own below normal priority (`split`): the recording is
//!   opened once and each part written lossless through the editor's [`ClipFiles`], with its
//!   sidecar, input track and picture. It takes as long as copying the parts' bytes, so it never
//!   holds one of the app's two workers. Each clip joins the library as it lands, so the wall
//!   shows the progress; the end toasts how many were made, or why it stopped.
//! - **The recording stays.** Nothing of it is changed or deleted; the user deletes it when they
//!   want the clips only.
//! - **One split per recording at a time**: a second ask for a recording whose split runs is
//!   ignored. Splits of different recordings run side by side, each on its thread.
//! - **Nothing to cut**: a game without rules (one the catalog does not know), its auto clips
//!   switched off, or no moment that meets a rule each toast the reason; the last two with
//!   "Open Games", the settings page that holds the game's rules.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_model::clip::Sidecar;
use bsp_model::event::{Event, EventDef};
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_policy::split::{self, Recording};
use bsp_store::library::ClipEntry;
use ui_editor::ClipFiles;
use ui_editor::logic::export::{ExportPlan, Made};
use ui_settings::Section;
use ui_theme::theme::icons;
use ui_theme::toasts::{ToastAction, WaysOut};

use super::App;

/// What a split's thread tells.
enum Heard {
    Made(Box<ClipEntry>),
    Ended(Result<(), String>),
}

/// A split that runs.
struct Run {
    recording: ClipId,
    made: usize,
    from: Receiver<Heard>,
}

/// The splits that run (module doc).
pub struct Splits {
    files: Arc<dyn ClipFiles>,
    runs: Vec<Run>,
}

impl Splits {
    pub fn new(files: Arc<dyn ClipFiles>) -> Self {
        Self { files, runs: Vec::new() }
    }

    /// No split runs.
    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.runs.is_empty()
    }
}

/// Why a recording makes no clip (module doc, Nothing to cut).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Nothing {
    /// The catalog does not know the game: it has no rules.
    NoRules,
    /// The user switched the game's auto clips off.
    Off,
    /// No moment meets a rule that is on.
    NoMoment,
}

/// The plans of the clips `settings` make of `recording` (module doc, The plan); `clock` gives
/// each clip its id and the time it is made, `utc_offset_minutes` the local time of its name.
pub fn plans(
    recording: &ClipEntry,
    settings: &Settings,
    clock: &dyn Clock,
    utc_offset_minutes: i32,
) -> Result<Vec<ExportPlan>, Nothing> {
    let sidecar = &recording.sidecar;
    let game = bsp_games::by_id(&sidecar.game).ok_or(Nothing::NoRules)?;
    let events = events_of(sidecar, game.events);
    let rounds: Vec<_> = sidecar
        .rounds
        .iter()
        .map(|round| (Timestamp::from_hns(round.at.as_hns()), round.state))
        .collect();
    let buffer = settings.for_game(&sidecar.game).recording.replay_buffer;
    let on = Recording {
        game: &sidecar.game,
        kinds: game.events,
        events: &events,
        rounds: &rounds,
        round_ends: game.round_ends,
        duration: sidecar.duration,
    };
    let split = split::split(&settings.auto_clips, buffer, on);
    if split.pieces.is_empty() {
        let off = split.stats.game_skipped > 0;
        return Err(if off { Nothing::Off } else { Nothing::NoMoment });
    }
    let plans = split.pieces.iter().map(|piece| {
        let moment = later(sidecar.created, piece.start);
        let made = Made {
            id: ClipId::new(clock),
            created: clock.wall_now(),
            local: moment.with_offset_minutes(utc_offset_minutes),
        };
        ExportPlan::part((sidecar, &recording.video_path), (piece.start, piece.end), made)
    });
    Ok(plans.collect())
}

/// The recording's markers as events at their offsets, those of kinds the game declares.
fn events_of(sidecar: &Sidecar, kinds: &[&'static EventDef]) -> Vec<Event> {
    sidecar
        .markers
        .iter()
        .filter_map(|marker| {
            let def = kinds.iter().find(|def| def.id == marker.kind)?;
            let at = Timestamp::from_hns(marker.at.as_hns());
            let mut event = Event::new(def, at, marker.source).after(marker.lead);
            event.value = marker.value;
            event.confidence = marker.confidence;
            Some(event)
        })
        .collect()
}

/// `wall` moved on by `span`.
fn later(wall: WallTime, span: TimeSpan) -> WallTime {
    WallTime::from_unix_millis(wall.as_unix_millis() + span.as_millis())
}

/// Split into clips on `clip` (module doc).
pub fn start(app: &mut App, ctx: &egui::Context, clip: ClipId) {
    let now = ctx.input(|input| input.time);
    if app.splits.runs.iter().any(|run| run.recording == clip) {
        return;
    }
    let Some(entry) = app.library.entry(clip).cloned() else { return };
    let offset = (app.sources.utc_offset_minutes)();
    let planned = plans(&entry, app.settings.settings(), app.clock.as_ref(), offset);
    let game = entry.sidecar.game_name.clone();
    let plans = match planned {
        Ok(plans) => plans,
        Err(Nothing::NoRules) => {
            let text = format!("Backspin has no auto clip rules for {game}, so nothing was cut.");
            app.toasts.info(now, text);
            return;
        }
        Err(Nothing::Off) => {
            let text =
                format!("Auto clips are off for {game}. Turn them on to split this recording.");
            app.toasts.warning(now, text, Some(open_games()));
            return;
        }
        Err(Nothing::NoMoment) => {
            let text = format!("No moment in this recording meets {game}'s auto clip rules.");
            app.toasts.warning(now, text, Some(open_games()));
            return;
        }
    };
    let count = plans.len();
    let (to, from) = mpsc::channel();
    let files = Arc::clone(&app.splits.files);
    let source = entry.video_path;
    if let Err(error) = spawn(files, (plans, source), (to, ctx.clone())) {
        tracing::warn!(%error, "split: no thread for the split");
        let ways = WaysOut::new(ToastAction::copy("Copy message", error.to_string()));
        app.toasts.error(now, "The split did not start. Try again.".to_owned(), ways);
        return;
    }
    app.splits.runs.push(Run { recording: clip, made: 0, from });
    let clips = if count == 1 { "1 clip".to_owned() } else { format!("{count} clips") };
    app.toasts.info(now, format!("Cutting {clips} from the recording."));
}

/// The way to the game's rules: the Games page, opened by [`follow`].
fn open_games() -> WaysOut {
    WaysOut::new(ToastAction::new(icons::GEAR, "Open Games", |ctx| {
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique(OPEN_GAMES), OpenGames));
    }))
}

/// A toast's "Open Games" was taken (`open_games`), under the id [`OPEN_GAMES`].
#[derive(Clone, Copy, Debug, Default)]
struct OpenGames;
const OPEN_GAMES: &str = "split-open-games";

/// Runs the cut of `plans` from `source` on a thread of its own (module doc, The cut).
fn spawn(
    files: Arc<dyn ClipFiles>,
    (plans, source): (Vec<ExportPlan>, PathBuf),
    (to, wake): (Sender<Heard>, egui::Context),
) -> std::io::Result<()> {
    let work = move || {
        ui_base::platform::lower_thread_priority();
        let ended = files.save_parts(plans, &source, &mut |entry| {
            // The app is gone when nobody listens; the clips are on disk and the next scan
            // finds them.
            let _app_gone = to.send(Heard::Made(Box::new(entry)));
            wake.request_repaint();
        });
        let _app_gone = to.send(Heard::Ended(ended));
        wake.request_repaint();
    };
    std::thread::Builder::new().name("ui-split".to_owned()).spawn(work).map(drop)
}

/// Takes what the splits' threads told: each clip joins the library, each end toasts; and a
/// toast's "Open Games".
pub fn follow(app: &mut App, ctx: &egui::Context) {
    let now = ctx.input(|input| input.time);
    let id = egui::Id::unique(OPEN_GAMES);
    if ctx.data_mut(|data| data.remove_temp::<OpenGames>(id)).is_some() {
        super::actions::open_settings(app, Section::Games);
    }
    let mut runs = std::mem::take(&mut app.splits.runs);
    runs.retain_mut(|run| {
        loop {
            let heard = match run.from.try_recv() {
                Ok(heard) => heard,
                Err(mpsc::TryRecvError::Empty) => return true,
                // A thread that ended without a word made what the library got from it.
                Err(mpsc::TryRecvError::Disconnected) => return false,
            };
            match heard {
                Heard::Made(entry) => {
                    run.made += 1;
                    app.library.put(*entry);
                }
                Heard::Ended(Ok(())) => {
                    let made = run.made;
                    let clips =
                        if made == 1 { "1 clip".to_owned() } else { format!("{made} clips") };
                    app.toasts.success(now, format!("Cut {clips} from the recording."), None);
                    return false;
                }
                Heard::Ended(Err(sentence)) => {
                    let ways = WaysOut::new(ToastAction::copy("Copy message", sentence.clone()));
                    app.toasts.error(now, sentence, ways);
                    return false;
                }
            }
        }
    });
    app.splits.runs = runs;
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bsp_model::clip::ClipKind;
    use bsp_model::game::GameId;
    use bsp_model::settings::Settings;
    use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
    use bsp_store::library::ClipEntry;

    use super::Nothing;
    use crate::app::walkthrough::{Clip, World};

    /// Recording `id` of `game`, the fixture's 3 s with `moments` (kind, second).
    fn recording(
        world: &World,
        (id, game): (u128, &'static str),
        moments: &[(&'static str, i64)],
    ) -> ClipEntry {
        let mut clip = Clip::new(id).real().kind(ClipKind::Recording).of(game, "Game");
        for &(kind, second) in moments {
            clip = clip.moments(kind, &[second]);
        }
        clip.write(&world.scratch.paths())
    }

    /// 2030, years after the walkthroughs' clips, so a clip dated back to its recording shows.
    fn clock() -> ManualClock {
        ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(1_900_000_000_000))
    }

    fn plans_of(entry: &ClipEntry, settings: &Settings) -> Result<usize, Nothing> {
        super::plans(entry, settings, &clock(), 0).map(|plans| plans.len())
    }

    #[test]
    fn a_fight_makes_one_auto_clip_created_now_and_named_by_its_moment() {
        let world = World::new("split-plans");
        let entry = recording(&world, (1, "cs2"), &[("kill", 1), ("kill", 2)]);
        let plans = super::plans(&entry, &Settings::default(), &clock(), 0).unwrap();
        let [plan] = plans.as_slice() else { panic!("one clip, got {}", plans.len()) };
        assert_eq!(plan.sidecar.kind, ClipKind::Auto);
        assert_eq!(plan.sidecar.source_clip, Some(entry.id));
        assert_eq!(plan.sidecar.created, clock().wall_now(), "created when cut, not dated back");
        assert_eq!((plan.in_at, plan.sidecar.markers.len()), (TimeSpan::ZERO, 2));
        let moment = entry.sidecar.created.to_civil();
        let named = format!("{:02}-{:02}-{:02}", moment.hour, moment.minute, moment.second);
        assert!(plan.stem.contains(&named), "{} names the recording's moment {named}", plan.stem);
    }

    #[test]
    fn a_recording_without_rules_off_or_without_a_moment_makes_no_clip() {
        let world = World::new("split-nothing");
        let unknown = recording(&world, (1, "no-such-game"), &[("kill", 1), ("kill", 2)]);
        assert_eq!(plans_of(&unknown, &Settings::default()), Err(Nothing::NoRules));
        let entry = recording(&world, (2, "cs2"), &[("kill", 1), ("kill", 2)]);
        let mut off = Settings::default();
        off.auto_clips.disabled_games.push(GameId::new("cs2"));
        assert_eq!(plans_of(&entry, &off), Err(Nothing::Off));
        // A death takes part in no rule as shipped; a kind CS2 does not declare reaches none.
        let quiet =
            recording(&world, (3, "cs2"), &[("death", 1), ("nonsense", 2), ("nonsense", 2)]);
        assert_eq!(plans_of(&quiet, &Settings::default()), Err(Nothing::NoMoment));
    }

    use bsp_model::time::{Clock, QpcClock};
    use bsp_store::AppPaths;
    use ui_editor::{ClipFiles, DiskFiles};

    use super::plans;

    /// The split of a local recording `BSP_LOCAL_RECORDING` (its video) by the settings in the
    /// folder `BSP_LOCAL_SETTINGS` (a copy of the config folder's `settings.json`), cut into the
    /// folder `BSP_LOCAL_OUT` instead of beside it; prints each part and the time the cut took.
    #[test]
    #[ignore = "local: the user's recording; set BSP_LOCAL_RECORDING, BSP_LOCAL_SETTINGS and BSP_LOCAL_OUT"]
    fn local_split_of_the_owners_recording() {
        let var = |name: &str| std::env::var_os(name).unwrap_or_else(|| panic!("{name} is set"));
        let video = std::path::PathBuf::from(var("BSP_LOCAL_RECORDING"));
        let out = std::path::PathBuf::from(var("BSP_LOCAL_OUT"));
        // A copy's folder: loading may set a file it cannot read aside.
        let config = std::path::PathBuf::from(var("BSP_LOCAL_SETTINGS"));
        let paths = AppPaths::new(config, out.clone(), out.clone());
        let settings = bsp_store::settings_file::load(&paths).settings;
        let entry = bsp_store::library::read_entry(&video).unwrap();
        let mut plans = plans(&entry, &settings, &QpcClock, 60).unwrap();
        for plan in &mut plans {
            plan.dir.clone_from(&out);
            println!("{} {} to {}", plan.stem, plan.in_at, plan.out_at);
        }
        let files = Arc::new(DiskFiles { export: Arc::new(|_, _| unreachable!("no export")) });
        let started = QpcClock.now();
        let mut made = 0;
        files.save_parts(plans, &video, &mut |_| made += 1).unwrap();
        println!("{made} clips in {}", QpcClock.now().since(started));
    }
}

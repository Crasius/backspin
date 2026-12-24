//! `Backspin Matches.exe`: the matches add-on's program.
//!
//! - **During a match** it reads champion, score and result once a second from the game's own
//!   API on this PC ([`league`]), and keeps one file per match ([`matches`]).
//! - **Between matches**, while the League client runs, it reads the finished matches from the
//!   client's list ([`client`], [`history`]): when it first sees the client, and after a match
//!   until the list tells how it ended.
//! - **In the app** a League clip's menu and details name its match, and the library groups the
//!   clips of a match, also those of a game whose clips only state their map ([`clips`],
//!   [`sessions`]).
//! - **On the user's click** it makes one video of a match's best kills ([`montage`]), one at a
//!   time on a thread of its own.
//!
//! It opens no window, reaches nothing outside this PC and changes no clip it did not make.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;
mod client;
mod clips;
mod history;
mod league;
mod matches;
mod montage;
mod portraits;
mod sessions;
mod words;

use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use bsp_addon::manifest::Manifest;
use bsp_addon::message::action::Outcome;
use bsp_addon::message::{FromAddon, Progress, Status, ToAddon};
use bsp_addon_kit::program::{self, Program};
use bsp_addon_kit::{menu, threads};
use bsp_events::poll::{PollThread, PollUpdate};
use bsp_integration::{PollDef, PollTracker, PollTrackerDef};
use bsp_ipc::{AddonServer, ClientId, addon_instance, addon_pipe_name};
use bsp_model::addon::AddonId;
use bsp_model::event::Event;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use bsp_store::{AppPaths, settings_file};

use crate::clips::Clip;
use crate::league::{MatchRound, Seen};
use crate::matches::Matches;

const ID: &str = "matches";
/// How often the League client is looked for between matches.
const LOOK: TimeSpan = TimeSpan::from_secs(30);
/// How often an app hears how far a video is.
const TOLD_EVERY: TimeSpan = TimeSpan::from_millis(250);

enum Mail {
    App(ClientId, ToAddon),
    /// The video job `job` of an app ended: the new clip and its sentence, or why not.
    Made(ClientId, u64, Result<(ClipId, String), String>),
    Game(PollUpdate),
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("The add-on ends: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    let Some(mut program) = Program::claim(&addon_instance(ID)?)? else {
        return Ok(());
    };
    let paths = paths()?;
    program.open_log(&paths, "addon-matches.log", Arc::new(QpcClock));
    if !settings_file::load(&paths).settings.addons.enabled(ID) {
        tracing::info!("The add-on is switched off.");
        return Ok(());
    }
    if let Err(error) = threads::lower_thread_priority() {
        tracing::warn!("The thread keeps normal priority: {error}");
    }
    let manifest: Manifest = serde_json::from_str(include_str!("../addon.json"))?;
    let id: AddonId = AddonId::new(ID).ok_or_else(|| io::Error::other("no add-on id"))?;

    let (post, mail) = mpsc::channel();
    let (app, made) = (post.clone(), post.clone());
    // A send fails only once the loop below ended.
    let server = program::serve(&addon_pipe_name(ID)?, move |client, command| {
        drop(app.send(Mail::App(client, command)));
    });
    let league = game_league::GAME.poll.as_ref().ok_or_else(|| io::Error::other("no API"))?;
    let def = PollDef {
        port: league.port,
        root_pem: league.root_pem,
        tracker: PollTrackerDef::of::<MatchRound, NoTracker>(),
    };
    let game = GameId::new(game_league::GAME.id);
    let poll = PollThread::start(game, &def, move |update| drop(post.send(Mail::Game(update))))
        .map_err(io::Error::other)?;

    let mut desk = Desk {
        manifest,
        matches: Matches::open(paths.addon_dir(&id)),
        folder: paths.addon_dir(&id),
        clips: Vec::new(),
        paths,
        server,
        watching: HashSet::new(),
        client: None,
        in_match: false,
        post: made,
        making: None,
    };
    let mut next_look = QpcClock.now();
    loop {
        // By the clock, not by silence: a match sends mail every second.
        if QpcClock.now() >= next_look {
            if desk.is_off() {
                tracing::info!("The add-on was switched off.");
                break;
            }
            desk.look();
            next_look = QpcClock.now() + LOOK;
        }
        let left = (next_look - QpcClock.now()).as_millis();
        match mail.recv_timeout(Duration::from_millis(u64::try_from(left).unwrap_or(0))) {
            Ok(Mail::App(client, command)) => {
                if desk.on_app(client, &command) {
                    break;
                }
            }
            Ok(Mail::Made(client, job, result)) => desk.on_made(client, job, result),
            Ok(Mail::Game(update)) => desk.on_game(&update),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    poll.join();
    desk.keep(Matches::close);
    // A video half written would stay behind.
    if let Some(making) = desk.making.take() {
        drop(making.join());
    }
    Ok(())
}

/// The user's folders; in a debug build those of a shot start of the app (`bsp_app::shot`).
fn paths() -> io::Result<AppPaths> {
    #[cfg(debug_assertions)]
    if let Some(data) = std::env::var_os("BSP_SHOT_DATA").map(PathBuf::from) {
        let clips =
            std::env::var_os("BSP_SHOT_CLIPS").map_or_else(|| data.join("clips"), PathBuf::from);
        return Ok(AppPaths::new(data.join("config"), data.join("local"), clips));
    }
    AppPaths::for_user()
}

struct Desk {
    manifest: Manifest,
    matches: Matches,
    clips: Vec<Clip>,
    paths: AppPaths,
    server: Option<AddonServer>,
    /// The apps whose library shows.
    watching: HashSet<ClientId>,
    /// The lockfile of the League client whose lists were read, and the account signed in there.
    client: Option<(String, String)>,
    /// The add-on's own folder.
    folder: PathBuf,
    in_match: bool,
    post: Sender<Mail>,
    /// The thread that makes a video.
    making: Option<JoinHandle<()>>,
}

impl Desk {
    /// One message of the app; whether the program ends.
    fn on_app(&mut self, client: ClientId, command: &ToAddon) -> bool {
        match command {
            ToAddon::Hello { contracts, .. } => {
                self.send(client, &program::welcome(&self.manifest, contracts));
            }
            ToAddon::QueryStatus => self.send(client, &FromAddon::Status(Status::default())),
            ToAddon::Shutdown => return true,
            ToAddon::Watch { on: true } => {
                self.watching.insert(client);
                self.push();
            }
            ToAddon::Watch { on: false } => {
                self.watching.remove(&client);
            }
            ToAddon::ClipActions { ask, clips } => {
                if clips.iter().any(|id| self.clips.iter().all(|clip| clip.id != *id)) {
                    self.clips = clips::scan(&self.paths);
                }
                let is_making = self.making.is_some();
                let offer = |id: &String| clips::offer(id, &self.clips, &self.matches, is_making);
                for answer in menu::answers(*ask, clips.iter().map(offer).collect()) {
                    self.send(client, &answer);
                }
            }
            ToAddon::Invoke { job, action, clip: Some(clip), .. } if action == clips::MONTAGE => {
                if let Err(sentence) = self.make(client, *job, clip) {
                    self.send(client, &FromAddon::Failed { job: *job, sentence });
                }
            }
            ToAddon::Pause | ToAddon::Resume => {}
            other => {
                let what = other.label().to_owned();
                let reason = "This add-on does not offer that.".to_owned();
                self.send(client, &FromAddon::CommandFailed { what, reason });
            }
        }
        false
    }

    /// Starts the video of the match the clip `clip` shows; why not, in the user's words.
    fn make(&mut self, client: ClientId, job: u64, clip: &str) -> Result<(), String> {
        if self.making.is_some() {
            return Err("Another highlights video is being made. Try again when it is done.".into());
        }
        self.clips = clips::scan(&self.paths);
        let (title, sources) = clips::montage(clip, &self.clips, &self.matches)
            .ok_or("The clips of this match do not hold enough kills for a video.")?;
        let storage = settings_file::load(&self.paths).settings.storage;
        let paths = self.paths.clone().with_storage(&storage);
        let notices = self.server.as_ref().map(|server| server.notices().clone());
        let post = self.post.clone();
        let work = move || {
            if let Err(error) = threads::lower_thread_priority() {
                tracing::warn!("The thread keeps normal priority: {error}");
            }
            let tell = |message: &FromAddon| {
                // An app that closed hears nothing; the video is made all the same.
                notices.as_ref().map(|notices| notices.send(client, message));
            };
            tell(&FromAddon::Started { job });
            let mut told = QpcClock.now();
            let mut progress = |done, total| {
                if QpcClock.now() - told >= TOLD_EVERY {
                    told = QpcClock.now();
                    tell(&FromAddon::Progress { job, progress: Progress { done, total } });
                }
            };
            let made = montage::make(&paths, &sources, &title, &mut progress);
            let made = made.map_err(|error| {
                tracing::warn!("The video {title} was not made: {error}");
                format!("The highlights video was not made: {error}.")
            });
            // Nobody reads it once the program ends.
            drop(post.send(Mail::Made(client, job, made)));
        };
        let thread = std::thread::Builder::new().name("matches-montage".to_owned()).spawn(work);
        self.making = Some(thread.map_err(|error| format!("The video did not start: {error}."))?);
        Ok(())
    }

    fn on_made(&mut self, client: ClientId, job: u64, made: Result<(ClipId, String), String>) {
        self.making = None;
        match made {
            Ok((clip, sentence)) => {
                tracing::info!("{sentence}");
                let clip = clip.to_string();
                self.send(client, &FromAddon::ClipChanged { clip });
                let (outcome, sentence) = (Outcome::Nothing, Some(sentence));
                self.send(client, &FromAddon::Done { job, outcome, sentence });
                self.push();
            }
            Err(sentence) => self.send(client, &FromAddon::Failed { job, sentence }),
        }
    }

    fn on_game(&mut self, update: &PollUpdate) {
        match update {
            PollUpdate::Answering(_) => self.in_match = true,
            PollUpdate::Snapshot(_, snapshot) => {
                if let Some(seen) = snapshot.get::<Seen>() {
                    self.keep(|matches| matches.see(seen, now()));
                }
            }
            PollUpdate::Silent(_) => self.pause(),
            // No `Silent` follows a failed round; `Answering` comes again if the match goes on.
            PollUpdate::Failed(_, why) => {
                tracing::warn!("The game's API: {why}");
                self.pause();
            }
        }
    }

    /// The game's API does not answer: the match is over, or goes on with the next round.
    fn pause(&mut self) {
        self.in_match = false;
        self.keep(Matches::close);
        self.push();
    }

    /// Reads the League client's list when there is something to learn from it (module doc).
    fn look(&mut self) {
        if self.in_match {
            return;
        }
        // No lockfile: the client does not run.
        let Some(lockfile) = client::lockfile().and_then(|file| client::read_short(&file)) else {
            return;
        };
        if let Err(error) = self.read_client(&lockfile) {
            tracing::info!("The League client's list did not read: {error}");
        }
    }

    /// Reads every account's list when the client or its account is new, and the signed-in one's
    /// after a match.
    fn read_client(&mut self, lockfile: &str) -> Result<(), String> {
        let get = client::reach(lockfile)?;
        let me = client::signed_in(&get)?;
        let run = Some((lockfile.to_owned(), me.riot_id()));
        let is_new = self.client != run;
        if !is_new && !self.matches.misses_result(now()) {
            return Ok(());
        }
        let others = if is_new { accounts::read(&self.folder) } else { Vec::new() };
        let list = client::matches(&get, &me, &others)?;
        tracing::info!("The League client lists {} matches.", list.len());
        if let Err(error) = accounts::add(&self.folder, &me.riot_id()) {
            tracing::warn!("The account was not kept: {error}");
        }
        self.client = run;
        portraits::fetch(&self.folder, list.iter().filter_map(|found| found.champion_id), &get);
        self.keep(|matches| matches.join(list));
        self.push();
        Ok(())
    }

    /// Whether the user switched the add-on off: `Shutdown` comes only from an app that is
    /// connected.
    fn is_off(&self) -> bool {
        !settings_file::load(&self.paths).settings.addons.enabled(ID)
    }

    fn keep(&mut self, change: impl FnOnce(&mut Matches) -> io::Result<()>) {
        if let Err(error) = change(&mut self.matches) {
            tracing::warn!("A match was not written: {error}");
        }
    }

    /// Hands the clips' lines, also those of clips saved since, to every app that shows its
    /// library.
    fn push(&mut self) {
        if self.watching.is_empty() {
            return;
        }
        self.clips = clips::scan(&self.paths);
        let slots = FromAddon::Slots(clips::slots(&self.clips, &self.matches));
        for client in &self.watching {
            self.send(*client, &slots);
        }
    }

    fn send(&self, client: ClientId, message: &FromAddon) {
        if let Some(server) = &self.server
            && let Err(error) = server.notices().send(client, message)
        {
            tracing::debug!("No answer to {client}: {error}");
        }
    }
}

/// Milliseconds since the Unix epoch.
fn now() -> i64 {
    QpcClock.wall_now().as_unix_millis()
}

/// The poll's tracker: this add-on reads the snapshots itself and derives no event.
#[derive(Debug, Default)]
struct NoTracker(Vec<Event>);

impl PollTracker for NoTracker {
    type Snapshot = Seen;

    fn feed(&mut self, _: &Seen, _: Timestamp) -> std::vec::Drain<'_, Event> {
        self.0.drain(..)
    }

    fn reset(&mut self) {}
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::Settings;

    use std::fs;

    use super::*;

    fn desk(name: &str) -> (PathBuf, Desk) {
        let root = std::env::temp_dir().join(format!("bsp-desk-{}-{name}", std::process::id()));
        drop(fs::remove_dir_all(&root));
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        let desk = Desk {
            manifest: serde_json::from_str(include_str!("../addon.json")).unwrap(),
            matches: Matches::open(root.join("matches")),
            folder: root.join("matches"),
            clips: Vec::new(),
            paths,
            server: None,
            watching: HashSet::new(),
            client: None,
            in_match: false,
            post: mpsc::channel().0,
            making: None,
        };
        (root, desk)
    }

    #[test]
    fn a_match_whose_last_round_failed_is_over_too() {
        let (_root, mut desk) = desk("failed");
        let game = GameId::new(game_league::GAME.id);
        desk.on_game(&PollUpdate::Answering(game.clone()));
        assert!(desk.in_match);
        desk.on_game(&PollUpdate::Failed(game, "cut off".to_owned()));
        assert!(!desk.in_match, "no Silent follows a failed round");
    }

    #[test]
    fn the_switch_is_read_again_while_it_runs() {
        let (root, desk) = desk("switch");
        let mut settings = Settings::default();
        settings.addons.set_enabled(AddonId::new(ID).unwrap(), true);
        settings_file::save(&desk.paths, &settings).unwrap();
        assert!(!desk.is_off());
        settings.addons.set_enabled(AddonId::new(ID).unwrap(), false);
        settings_file::save(&desk.paths, &settings).unwrap();
        assert!(desk.is_off());
        fs::remove_dir_all(root).unwrap();
    }
}

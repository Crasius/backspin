//! `Backspin Matches.exe`: the matches add-on's program.
//!
//! - **During a match** it reads champion, score and result once a second from the game's own
//!   API on this PC ([`league`]), and keeps one file per match ([`mod@matches`]).
//! - **Between matches**, while the League client runs, it reads the finished matches from the
//!   client's list ([`client`], [`history`]): when it first sees the client, and after a match
//!   until the list tells how it ended.
//!   Then it copies each match's kills and the player's build on a thread of its own ([`feeds`],
//!   [`build`]): the client may fetch them first.
//! - **In the app** a League clip's menu and details name its match, and the library groups the
//!   clips of a match, also those of a game whose clips only state their map ([`clips`],
//!   [`sessions`]).
//! - **In Counter-Strike 2** the score comes from the game's own Game State Integration
//!   ([`cs2`]), once the user switched that on.
//! - **In Deadlock** the game's log tells when a match ran, and a public service how it went
//!   ([`deadlock`]), once the user switched that on.
//! - **On the user's click** it makes one video of a match's best kills ([`montage`]) or a copy
//!   with a clean microphone ([`voice`]), or sends a clip to the user's Discord channel
//!   ([`discord`]): one job at a time ([`jobs`]).
//! - **By itself**, each behind a switch that starts off ([`page`], [`prefs`]): tags, the video
//!   after a match and the recording of whole matches ([`auto`]).
//!
//! It opens no window. Nothing goes past this PC but a clip the user sends and, with its switch on,
//! the number of a Deadlock match. It changes no video it did not make, and in a clip's file only
//! the tags.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

bsp_i18n::catalog!("en", "de", "es");

mod accounts;
mod auto;
mod build;
mod card;
mod client;
mod clips;
mod cs2;
mod deadlock;
mod discord;
mod export;
mod feeds;
mod history;
mod jobs;
mod league;
mod logos;
mod looks;
mod matches;
mod montage;
mod page;
mod phone;
mod play;
mod portraits;
mod prefs;
mod preview;
mod sessions;
mod sheet;
mod tagging;
mod told;
mod voice;
mod vpk;
mod whole;
mod words;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use bsp_addon::manifest::Manifest;
use bsp_addon::message::{FromAddon, Status, ToAddon};
use bsp_addon_kit::program::{self, Program};
use bsp_addon_kit::view::OpenView;
use bsp_addon_kit::{language, menu, threads};
use bsp_events::gsi::GsiListener;
use bsp_events::poll::{PollThread, PollUpdate};
use bsp_i18n::{Kept, system_language, t};
use bsp_integration::{PollDef, PollTracker, PollTrackerDef};
use bsp_ipc::{AddonServer, ClientId, FromClient, addon_instance, addon_pipe_name};
use bsp_model::addon::AddonId;
use bsp_model::event::Event;
use bsp_model::game::GameId;
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use bsp_store::{AppPaths, settings_file};

use crate::clips::{Clip, Desktop};
use crate::jobs::{Asker, Ended};
use crate::league::{MatchRound, Seen};
use crate::page::{Ask, Model};
use crate::prefs::Prefs;
use crate::told::Known;
use crate::whole::{Heard, Whole};

const ID: &str = "matches";
/// How often the League client is looked for between matches.
const LOOK: TimeSpan = TimeSpan::from_secs(30);
/// How many looks ask for a match's kills until the client has them (our own bound: 10 minutes).
const TRIES: u32 = 20;

enum Mail {
    App(ClientId, ToAddon),
    /// The app `ClientId` closed its end.
    Gone(ClientId),
    /// The running job ended.
    Ended(Asker, Ended),
    Game(PollUpdate),
    Cs2(Box<cs2::Report>),
    /// What was asked of Deadlock's last matches.
    Deadlock(Box<deadlock::follow::Brought>),
    Recorder(Heard),
    /// The kills of the matches were copied but for these.
    Feeds(Vec<(i64, i64)>),
    /// The user's change on the add-on's page.
    Page(Ask),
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
    let id: AddonId = AddonId::new(ID).ok_or_else(|| io::Error::other("no add-on id"))?;
    program.open_log(&paths, "addon-matches.log", Arc::new(QpcClock));
    let settings = settings_file::load(&paths).settings;
    language::start(&settings, system_language());
    if !settings.addons.enabled(ID) {
        tracing::info!("The add-on is switched off.");
        // It may have been switched off while it did not run: the game's folder is left clean.
        cs2::feed::remove(Known::open(&paths.addon_dir(&id)).cs2.folder())?;
        phone::clean(&paths.addon_dir(&id));
        return Ok(());
    }
    if let Err(error) = threads::lower_thread_priority() {
        tracing::warn!("The thread keeps normal priority: {error}");
    }
    let manifest: Manifest = serde_json::from_str(include_str!("../addon.json"))?;

    let (post, mail) = mpsc::channel();
    let (app, made) = (post.clone(), post.clone());
    // A send fails only once the loop below ended.
    let server = program::serve(&addon_pipe_name(ID)?, move |client, heard| {
        drop(app.send(match heard {
            FromClient::Command(command) => {
                language::heard(&command);
                Mail::App(client, command)
            }
            FromClient::Gone => Mail::Gone(client),
        }));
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

    let folder = paths.addon_dir(&id);
    let mut desk = Desk { server, ..Desk::new(manifest, paths, folder, made) };
    phone::clean(&desk.folder);
    logos::fetch(&desk.folder);
    desk.apply();
    desk.show_page();
    let mut next_look = QpcClock.now();
    loop {
        // By the clock, not by silence: a match sends mail every second.
        if QpcClock.now() >= next_look {
            if desk.is_off() {
                tracing::info!("The add-on was switched off.");
                break;
            }
            desk.look();
            desk.follow_deadlock();
            desk.settle();
            next_look = QpcClock.now() + LOOK;
        }
        let left = (next_look - QpcClock.now()).as_millis();
        match mail.recv_timeout(Duration::from_millis(u64::try_from(left).unwrap_or(0))) {
            Ok(mail) => {
                if desk.on_mail(mail) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    poll.join();
    desk.stop_recording(&mail);
    desk.keep(|known| known.league.close().and(known.cs2.close()));
    if desk.is_off() {
        // Nothing listens any more: the game's folder is left as it was.
        desk.prefs.cs2 = false;
        desk.apply();
    }
    std::mem::take(&mut desk.views).into_values().for_each(OpenView::close);
    phone::clean(&desk.folder);
    // A video half written would stay behind.
    if let Some(working) = desk.working.take() {
        drop(working.join());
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
    known: Known,
    clips: Vec<Clip>,
    paths: AppPaths,
    server: Option<AddonServer>,
    /// The apps whose library shows.
    watching: HashSet<ClientId>,
    /// The clips that changed while no library showed.
    unseen: BTreeSet<String>,
    /// The lockfile of the League client whose lists were read, and the account signed in there.
    client: Option<(String, String)>,
    /// The add-on's own folder.
    folder: PathBuf,
    /// The matches whose kills are still to copy, and how often that is tried again.
    feedless: Vec<(i64, i64)>,
    tries: u32,
    /// Kills are being copied.
    is_copying: bool,
    in_match: bool,
    post: Sender<Mail>,
    /// The thread of the running job.
    working: Option<JoinHandle<()>>,
    prefs: Prefs,
    /// What the add-on's page shows.
    page: Arc<Mutex<Model>>,
    /// The pages open in the apps, by app and its number.
    views: HashMap<(ClientId, u32), OpenView>,
    /// Counter-Strike 2's posts, while they are wanted.
    feed: Option<GsiListener>,
    cs2_problem: Option<Kept>,
    deadlock: deadlock::follow::State,
    whole: Whole,
    /// The game and the time of every match's end, until its video is seen to.
    over: Vec<(&'static str, i64)>,
    /// The videos of the last match still to make.
    waiting: Vec<jobs::Work>,
    /// Clips may have a match by now that they are not tagged with.
    is_untagged: bool,
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "its messages; its jobs and what it does by itself have files of their own"
)]
impl Desk {
    fn new(manifest: Manifest, paths: AppPaths, folder: PathBuf, post: Sender<Mail>) -> Self {
        Self {
            manifest,
            known: Known::open(&folder),
            clips: Vec::new(),
            paths,
            server: None,
            watching: HashSet::new(),
            unseen: BTreeSet::new(),
            client: None,
            feedless: Vec::new(),
            tries: 0,
            is_copying: false,
            in_match: false,
            post,
            working: None,
            prefs: prefs::read(&folder),
            page: Arc::default(),
            views: HashMap::new(),
            feed: None,
            cs2_problem: None,
            deadlock: deadlock::follow::State::default(),
            whole: Whole::default(),
            over: Vec::new(),
            waiting: Vec::new(),
            is_untagged: true,
            folder,
        }
    }

    /// Handles `mail`; whether the add-on ends.
    fn on_mail(&mut self, mail: Mail) -> bool {
        match mail {
            Mail::App(client, command) => return self.on_app(client, &command),
            Mail::Gone(client) => self.on_gone(client),
            Mail::Ended(asker, ended) => self.on_ended(asker, ended),
            Mail::Game(update) => self.on_game(&update),
            Mail::Cs2(report) => self.on_cs2(&report),
            Mail::Deadlock(brought) => self.on_deadlock(*brought),
            Mail::Recorder(heard) => self.whole.hear(&heard),
            Mail::Feeds(missing) => self.on_feeds(missing),
            Mail::Page(ask) => self.on_ask(ask),
        }
        false
    }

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
                let unseen: Vec<String> = std::mem::take(&mut self.unseen).into_iter().collect();
                self.changed(&unseen, None);
                self.push();
            }
            ToAddon::Watch { on: false } => {
                self.watching.remove(&client);
            }
            ToAddon::ClipActions { ask, clips, .. } => {
                if clips.iter().any(|id| self.clips.iter().all(|clip| clip.id != *id)) {
                    self.clips = clips::scan(&self.paths);
                }
                let desktop = Desktop {
                    is_working: self.working.is_some(),
                    has_channel: discord::is_set(),
                    menu: self.prefs.menu,
                    cut: self.prefs.cut,
                };
                let offer = |id: &String| clips::offer(id, &self.clips, &self.known, desktop);
                for answer in menu::answers(*ask, clips.iter().map(offer).collect()) {
                    self.send(client, &answer);
                }
            }
            ToAddon::Invoke { job, action, clip: Some(clip), .. } => {
                if let Err(sentence) = self.invoke(client, *job, (action, clip)) {
                    self.send(client, &FromAddon::Failed { job: *job, sentence });
                }
            }
            ToAddon::OpenView { open, view, section, clip } => {
                self.open_view(client, *open, (view, section), clip.as_deref());
            }
            ToAddon::CloseView { open } => {
                if let Some(view) = self.views.remove(&(client, *open)) {
                    view.close();
                }
            }
            // `language::heard` took it over on the pipe's thread.
            ToAddon::SetLanguage { .. } => {
                self.push();
                self.views.values().for_each(OpenView::draw_again);
                self.name_looks();
            }
            ToAddon::Pause | ToAddon::Resume => {}
            other => {
                let what = other.label().to_owned();
                let reason = t!("clips.not_offered").to_owned();
                self.send(client, &FromAddon::CommandFailed { what, reason });
            }
        }
        false
    }

    fn on_gone(&mut self, client: ClientId) {
        self.watching.remove(&client);
        for (_, view) in self.views.extract_if(|(of, _), _| *of == client) {
            view.close();
        }
    }

    /// Opens the add-on's page, or its sheet for `clip`, in the app `client` as its view `open`.
    fn open_view(
        &mut self,
        client: ClientId,
        open: u32,
        (view, section): (&str, &str),
        clip: Option<&str>,
    ) {
        let notices = self.server.as_ref().map(|server| server.notices().clone());
        let draw = match view {
            page::VIEW => {
                self.show_page();
                self.show_sample();
                let post = self.post.clone();
                Ok(page::draw(Arc::clone(&self.page), move |ask| {
                    drop(post.send(Mail::Page(ask)));
                }))
            }
            sheet::VIEW => {
                let clip = clip.and_then(|id| clips::for_phone(id, &self.clips, &self.known));
                let app = notices;
                let close = move || {
                    let ended = FromAddon::ViewResult { open, done: true };
                    // An app that closed has no sheet any more.
                    let _app_gone = app.as_ref().map(|app| app.send(client, &ended));
                };
                clip.ok_or_else(|| t!("clips.gone").to_owned()).map(|(video, title)| {
                    sheet::draw(phone::Offer::start(video, title, self.folder.clone()), close)
                })
            }
            _ => Err(t!("page.no_view", view)),
        };
        let answer = draw.and_then(|draw| {
            OpenView::open(section, format!("matches-view-{open}"), draw)
                .map_err(|error| t!("page.not_opened", error = error.to_string()))
        });
        match answer {
            Ok(view) => {
                self.views.insert((client, open), view);
                self.send(client, &FromAddon::ViewOpened { open });
            }
            Err(sentence) => self.send(client, &FromAddon::ViewFailed { open, sentence }),
        }
    }

    fn on_game(&mut self, update: &PollUpdate) {
        if !self.prefs.league {
            if self.in_match {
                self.pause();
                // Half a match gets no video.
                self.over.retain(|(game, _)| *game != game_league::GAME.id);
            }
            return;
        }
        match update {
            PollUpdate::Answering(_) => self.play_on(),
            PollUpdate::Snapshot(_, snapshot) => {
                // It was switched on while the match runs.
                self.play_on();
                if let Some(seen) = snapshot.get::<Seen>() {
                    self.keep(|known| known.league.see(seen, now()));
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

    /// The game's API answers: a match runs.
    fn play_on(&mut self) {
        let was_playing = std::mem::replace(&mut self.in_match, true);
        self.turned(game_league::GAME.id, was_playing, true);
    }

    /// The game's API does not answer: the match is over, or goes on with the next round.
    fn pause(&mut self) {
        let was_playing = std::mem::replace(&mut self.in_match, false);
        self.keep(|known| known.league.close());
        self.turned(game_league::GAME.id, was_playing, false);
    }

    /// Reads the League client's list when there is something to learn from it (module doc).
    fn look(&mut self) {
        if self.in_match || !self.prefs.league {
            return;
        }
        // No lockfile: the client does not run.
        let Some(lockfile) = client::lockfile().and_then(|file| client::read_short(&file)) else {
            return;
        };
        if let Err(error) = self.read_client(&lockfile) {
            tracing::info!("The League client's list did not read: {error}");
        }
        self.copy_feeds(lockfile);
    }

    /// Copies the kills that are still missing on a thread of its own.
    fn copy_feeds(&mut self, lockfile: String) {
        if self.is_copying || self.feedless.is_empty() || self.tries == 0 {
            return;
        }
        self.tries -= 1;
        let games = std::mem::take(&mut self.feedless);
        let (folder, post, asked) = (self.folder.clone(), self.post.clone(), games.clone());
        let copy = move || {
            let missing = client::reach(&lockfile).and_then(|get| {
                let names = client::names(&get)?;
                // The kills do not wait for the lists that only the builds need.
                let lists = build::shelf(&get)
                    .inspect_err(|error| tracing::info!("No augments and items: {error}"))
                    .ok();
                let known = (&names, lists.as_ref());
                let missing = feeds::fetch(&folder, games.clone(), known, &get);
                let mut ids = BTreeSet::new();
                for feed in games.iter().filter_map(|(game, _)| feeds::of(&folder, *game)) {
                    if let (Some(build), Some(lists)) = (&feed.build, &lists) {
                        build.fetch(&folder, lists, &get);
                    }
                    ids.extend(feed.names.into_keys());
                }
                portraits::fetch(&folder, ids, &get);
                Ok(missing)
            });
            // Fails only once the program ends.
            drop(post.send(Mail::Feeds(missing.unwrap_or(games))));
        };
        match std::thread::Builder::new().name("kill feeds".to_owned()).spawn(copy) {
            Ok(_) => self.is_copying = true,
            Err(error) => {
                tracing::warn!("The kills were not copied: {error}");
                self.feedless = asked;
            }
        }
    }

    fn on_feeds(&mut self, missing: Vec<(i64, i64)>) {
        self.is_copying = false;
        self.feedless.extend(missing);
        // The runs' tags wait for them.
        self.is_untagged = true;
        self.push();
    }

    /// Reads every account's list when the client or its account is new, and the signed-in one's
    /// after a match.
    fn read_client(&mut self, lockfile: &str) -> Result<(), String> {
        let get = client::reach(lockfile)?;
        let me = client::signed_in(&get)?;
        let run = Some((lockfile.to_owned(), me.riot_id()));
        let is_new = self.client != run;
        if !is_new && !self.known.league.misses_result(now()) {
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
        self.tries = TRIES;
        self.keep(|known| known.league.join(list));
        self.copy_looks(lockfile.to_owned());
        // Also older ones than the client lists: it still tells each by its number.
        self.feedless = self.known.league.games();
        self.is_untagged = true;
        self.push();
        Ok(())
    }

    /// Reads who played and in which skin, beside the program: Riot's list may answer late.
    fn copy_looks(&self, lockfile: String) {
        let Some(logs) = client::game_logs() else { return };
        let (folder, matches) = (self.folder.clone(), self.known.league.all().to_vec());
        let copy = move || match client::reach(&lockfile) {
            Ok(get) => looks::fetch(&folder, &logs, &matches, &get, &looks::list),
            Err(error) => tracing::info!("No skins: {error}"),
        };
        if let Err(error) = std::thread::Builder::new().name("skins".to_owned()).spawn(copy) {
            tracing::warn!("The skins were not read: {error}");
        }
    }

    /// Reads the names of the champions and skins in the language the app speaks now.
    fn name_looks(&self) {
        let folder = self.folder.clone();
        let name = move || looks::translate(&folder, &looks::list);
        if let Err(error) = std::thread::Builder::new().name("names".to_owned()).spawn(name) {
            tracing::warn!("The names were not read: {error}");
        }
    }

    /// Whether the user switched the add-on off: `Shutdown` comes only from an app that is
    /// connected.
    fn is_off(&self) -> bool {
        !settings_file::load(&self.paths).settings.addons.enabled(ID)
    }

    fn keep(&mut self, change: impl FnOnce(&mut Known) -> io::Result<()>) {
        if let Err(error) = change(&mut self.known) {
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
        let slots = FromAddon::Slots(clips::slots(&self.clips, &self.known, self.prefs.library));
        let matches = FromAddon::Matches(self.known.history());
        for client in &self.watching {
            self.send(*client, &slots);
            self.send(*client, &matches);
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
        let manifest = serde_json::from_str(include_str!("../addon.json")).unwrap();
        let desk = Desk::new(manifest, paths, root.join("matches"), mpsc::channel().0);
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

    #[test]
    fn league_of_legends_is_followed_only_while_it_is_wanted() {
        let (root, mut desk) = desk("league");
        let answering = || PollUpdate::Answering(GameId::new(game_league::GAME.id));
        desk.on_game(&answering());
        assert!(desk.in_match);
        desk.prefs.league = false;
        desk.on_game(&answering());
        assert!(!desk.in_match, "switched off while it runs");
        assert!(desk.over.is_empty(), "half a match gets no video");
        desk.prefs.league = true;
        desk.on_game(&answering());
        assert!(desk.in_match);
        drop(fs::remove_dir_all(root));
    }
}

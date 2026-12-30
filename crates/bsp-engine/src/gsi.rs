//! The games' push integrations as the settings switch them (rule `anticheat`, AC-04; rule
//! `desktop`, Network): one config file per installed push game in its folder, one
//! token, one loopback listener for all of them and a tracker per game. The push games are the
//! registry's (`bsp_games::gsi_games`), each with its `bsp_integration::GsiDef`.
//!
//! - **Installed** (`integrations.installed`, a game per Install the user pressed): the token
//!   from `AppPaths::gsi_token_file` (made once with `gsi_config::new_token`, written atomically,
//!   never logged), `gsi_config::install` into the folder `find_config_dir` finds for the game,
//!   and while any push game is installed `GsiListener::start` on `gsi_port`. A port another
//!   program holds is `HealthIssue::GsiPortInUse`; the control thread retries every 30 s until the
//!   listener starts. A game that is not found, or whose file is not written, is reported under
//!   its integration's label (`CommandFailed`, "Counter-Strike 2 integration"); the listener and
//!   the other games run anyway, and the next settings change tries that install again.
//! - **Removed:** a push game that is not listed has its file removed (`gsi_config::uninstall`)
//!   at the first settings of a run and after the user pressed Remove, so a Remove while the
//!   recorder was not running still takes the file away. Only a file with this data folder's
//!   token goes, and without a token file nothing is looked for: no file of ours can exist, and a
//!   test with a scratch folder never touches the user's game folders. A game whose file is gone
//!   is not looked for again until it is installed. With no push game listed the listener stops.
//! - **Payloads.** The listener's sink stamps each payload on arrival and hands it to the
//!   control channel (bounded; a full channel drops the payload, logged with the game's label).
//!   The control thread hands [`Gsi::feed`] what the game's code said of it and passes its events
//!   on; the first payload of each game in a run is logged, so the log names the games that post.
//! - **Matches and modes.** Each new match a tracker follows is logged once with the raw values
//!   the game sent (`Counter-Strike 2 integration: match mode deathmatch, map de_mirage`), so the
//!   live values can be checked against real games; the lines a game's code wants logged come
//!   with its answer (`Said::notes`; CS2's weapons and rounds, crate `game-cs2`). [`Gsi::admits`] asks the match gate
//!   (`Gsi::gate`) whether its events may become auto clips with the settings, and logs
//!   once per match that a mode's auto clips are off; [`Gsi::mode_off`] gives the status the
//!   mode and the map while they are.
//! - **Numbers off the picture** (`crate::detect`, Numbers): the game's code says after each
//!   payload whether it wants them ([`Gsi::wants_counts`]). Per match one line names the form
//!   they were read in, or says at the match's end that it asked and they were never read.
//! - **Status** (`control::sources::integrations`): the arrival of each game's last payload
//!   ([`Gsi::last_payload`]) and what keeps it from working ([`Gsi::problem`]): its install's
//!   failure until an install works or the user removes it, else a failure of the token or the
//!   listener until the listener starts. A taken port is [`Gsi::port_in_use`].
//! - **New versions.** A package that says something else of its game counts at once: its kinds and
//!   modes for the next payload, its config file by being written anew, which the game reads at its
//!   next start. The listener goes on, unless the game has another Steam app, by which it tells
//!   whose payload one is.
//! - **Port change:** the listener restarts on the new port and every installed game's file is
//!   rewritten.
//! - **Silent** ([`Gsi::silent`], `HealthIssue::IntegrationSilent`): the game the watcher sees
//!   has its push integration installed and working, and no payload of it came since the game
//!   was seen. A game reads its config file only when it starts (CS2
//!   turned on 3 min after its start sent nothing for 9 min; restarted, its first payload came
//!   4 s after the start), so the user must hear it rather than wait. The issue stands from
//!   [`SILENT_AFTER`] after the sighting, or at once when the file was written later than that: a
//!   game that ran that long before the file existed read its config folder without it, and
//!   waiting proves nothing. A file written inside that span waits for its end, since a game that
//!   just started may still read it. The first payload, the game going or the integration's
//!   removal clears it; a failed install or a taken port is shown as its own problem instead.
//! - **No game code.** Folders, components and trackers come from each game's `GsiDef`, labels
//!   from its name; a new push game changes nothing here.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;

use bsp_events::gsi::{GsiError, GsiListener};
use bsp_events::gsi_config;
use bsp_i18n::{Text, t, text};
use bsp_integration::{Game, Said, SaidMatch};
use bsp_model::clip::FacetKind;
use bsp_model::event::Event;
use bsp_model::game::{GameId, GameProfile, GameSource, ModeDef};
use bsp_model::settings::IntegrationSettings;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_store::{AppPaths, atomic};

/// What a failure of the listener or the token is reported under; a game's own failures carry
/// its integration's label ([`label`]).
pub(crate) const INTEGRATIONS: Text = text!("source.games");

/// How long a game that runs with its push integration installed may stay silent (module doc,
/// Silent): our own. A game whose integration works posts at its start and at least every 30 s
/// after (the config's heartbeat, `bsp_events::gsi_config`); CS2's first payload came 4 s after
/// its start. Two heartbeats leave a slow start (a shader cache rebuilt after a
/// driver update, a cold disk) its room without keeping the user waiting for minutes.
pub(crate) const SILENT_AFTER: TimeSpan = TimeSpan::from_secs(60);

/// "Counter-Strike 2 integration": what a push game's failures and log lines are reported under.
pub(crate) fn label(game: &Game) -> String {
    GameSource::LocalApiPush.label(game.name)
}

/// [`label`] of the game of `id`, by its id when the registry does not know it.
pub(crate) fn label_of(id: &GameId) -> String {
    GameSource::LocalApiPush.label(bsp_games::by_id(id).map_or(id.as_str(), |game| game.name))
}

/// An installed game's file: its folder, the port it names and when this run wrote it.
struct Written {
    dir: PathBuf,
    port: u16,
    at: Timestamp,
}

/// The match a tracker follows as the log saw it last (module doc, Matches and modes).
struct MatchLog {
    mode_value: String,
    map: String,
    /// The line that its mode's auto clips are off was logged.
    off_said: bool,
    /// Whether the numbers its picture shows were asked for, and whether they were read (module
    /// doc, Numbers off the picture).
    asked: bool,
    is_read: bool,
}

/// The integrations' state on the control thread.
pub(crate) struct Gsi {
    /// The push games this run knew, also those whose add-on the user has switched off since
    /// (module doc).
    games: Vec<&'static Game>,
    listener: Option<GsiListener>,
    /// Each installed game's file (module doc, Silent).
    installed: BTreeMap<GameId, Written>,
    /// The push games not listed whose file this run removed or found gone (module doc, Removed).
    removed: BTreeSet<GameId>,
    port_in_use: Option<u16>,
    /// Why the token or the listener failed, until the listener starts (module doc, Status).
    failure: Option<String>,
    /// Why an installed game's file was not written, until it is (module doc, Status).
    install_failures: BTreeMap<GameId, String>,
    /// The arrival of each game's last payload in this run; the first one is logged.
    heard: BTreeMap<GameId, Timestamp>,
    /// Each game's current match as logged (module doc, Matches and modes).
    matches: BTreeMap<GameId, MatchLog>,
    /// What each game's code said of its last payload, without the events.
    said: BTreeMap<GameId, Said>,
}

/// What the match gate lets through (module doc, Matches and modes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MatchGate {
    /// The events may become auto clips.
    Open,
    /// No match is known yet: no auto clip.
    NoMatch,
    /// The match runs in a mode the user keeps off.
    ModeOff(&'static ModeDef),
}

impl Default for Gsi {
    /// The registry's push games, nothing installed yet.
    fn default() -> Self {
        Self {
            games: bsp_games::gsi_games().collect(),
            said: BTreeMap::new(),
            listener: None,
            installed: BTreeMap::new(),
            removed: BTreeSet::new(),
            port_in_use: None,
            failure: None,
            install_failures: BTreeMap::new(),
            heard: BTreeMap::new(),
            matches: BTreeMap::new(),
        }
    }
}

impl Gsi {
    /// Follows `settings` at `now` (module doc). `sink` makes the listener's payload sink; `fail`
    /// takes what failed and why, for `CommandFailed`. What could start keeps running.
    pub(crate) fn apply<S>(
        &mut self,
        (settings, now): (&IntegrationSettings, Timestamp),
        paths: &AppPaths,
        sink: impl FnOnce() -> S,
        mut fail: impl FnMut(&str, String),
    ) where
        S: FnMut(&'static Game, &str) -> bool + Send + 'static,
    {
        let now_pushing: Vec<&'static Game> = bsp_games::gsi_games().collect();
        let serves = |game: &Game| now_pushing.iter().any(|own| own.id == game.id);
        let listed =
            |game: &&'static Game| settings.installed.contains(&game.game_id()) && serves(game);
        if now_pushing.iter().filter(|game| self.learn(game)).count() > 0 {
            self.stop();
        }
        self.install_failures.retain(|id, _| settings.installed.contains(id));
        let gone: Vec<&'static Game> = self
            .games
            .iter()
            .copied()
            .filter(|game| !listed(game) && !self.removed.contains(&game.game_id()))
            .collect();
        if !gone.is_empty() {
            match read_token(paths) {
                Ok(token) => gone.into_iter().for_each(|game| self.remove(game, token.as_deref())),
                Err(error) => tracing::warn!("the GSI token file was not read: {error}"),
            }
        }
        let installed: Vec<&'static Game> = self.games.iter().copied().filter(listed).collect();
        if installed.is_empty() {
            self.stop();
            self.port_in_use = None;
            self.failure = None;
            return;
        }
        let port = settings.gsi_port;
        let listening = self.listener.as_ref().is_some_and(|l| l.port() == port);
        let written = |game: &&'static Game| {
            self.installed.get(&game.game_id()).is_some_and(|f| f.port == port)
        };
        let pending: Vec<&'static Game> = installed.into_iter().filter(|g| !written(g)).collect();
        if listening && pending.is_empty() {
            return;
        }
        let token = match read_or_create_token(paths) {
            Ok(token) => token,
            Err(error) => {
                let reason = t!("source.token", error = error.to_string());
                self.failure = Some(reason.clone());
                fail(INTEGRATIONS.get(), reason);
                return;
            }
        };
        self.failure = None;
        if !listening {
            self.start_listener(port, &token, sink, &mut fail);
        }
        for game in pending {
            let id = game.game_id();
            match install(game, port, &token) {
                Ok(dir) => {
                    self.installed.insert(id.clone(), Written { dir, port, at: now });
                    self.removed.remove(&id);
                    self.install_failures.remove(&id);
                }
                Err(reason) => {
                    self.install_failures.insert(id, reason.clone());
                    fail(&label(game), reason);
                }
            }
        }
    }

    /// Takes `game` as its package says it now (module doc, New versions); whether the listener has to
    /// start anew for it, which serves the games it was started with.
    fn learn(&mut self, game: &'static Game) -> bool {
        let Some(own) = self.games.iter_mut().find(|own| own.id == game.id) else {
            self.games.push(game);
            return true;
        };
        let old = std::mem::replace(own, game);
        if old.gsi != game.gsi {
            self.installed.remove(&game.game_id());
        }
        old.steam_app_id != game.steam_app_id
    }

    /// (Re)starts the listener on `port`; a taken port is kept for the retry (module doc).
    fn start_listener<S>(
        &mut self,
        port: u16,
        token: &str,
        sink: impl FnOnce() -> S,
        fail: &mut impl FnMut(&str, String),
    ) where
        S: FnMut(&'static Game, &str) -> bool + Send + 'static,
    {
        self.stop();
        self.port_in_use = None;
        match GsiListener::start(port, token, self.games.clone(), sink()) {
            Ok(listener) => self.listener = Some(listener),
            Err(GsiError::PortInUse { port }) => self.port_in_use = Some(port),
            Err(error) => {
                let reason = error.to_string();
                self.failure = Some(reason.clone());
                fail(INTEGRATIONS.get(), reason);
            }
        }
    }

    /// The listener is down because its port was taken: the next [`Gsi::apply`] tries again.
    pub(crate) fn wants_retry(&self) -> bool {
        self.port_in_use.is_some()
    }

    /// Takes what the code of `game` said of a payload received at `at`; its events go to `out`.
    pub(crate) fn feed(
        &mut self,
        game: &GameId,
        said: Said,
        at: Timestamp,
        out: impl FnMut(Event),
    ) {
        let Some(game) = self.game(game) else { return };
        if self.heard.insert(game.game_id(), at).is_none() {
            tracing::info!("{}: the first payload of this run arrived", label(game));
        }
        said.events.iter().filter_map(|event| event.received(game.events)).for_each(out);
        let wants = said.wants_counts;
        let said = Said { events: Vec::new(), ..said };
        let notes = self.said.entry(game.game_id()).insert_entry(said).get().notes.clone();
        self.log_match(game);
        for note in notes {
            tracing::info!("{}: {note}", label(game));
        }
        if let Some(seen) = self.matches.get_mut(&game.game_id()) {
            seen.asked |= wants;
        }
    }

    /// The numbers of `game`'s picture were read in `form`.
    pub(crate) fn counted(&mut self, game: &GameId, form: &str) {
        if let Some(seen) = self.matches.get_mut(game).filter(|seen| !seen.is_read) {
            seen.is_read = true;
            tracing::info!("{}: its picture's numbers are read, form {form}", label_of(game));
        }
    }

    /// Whether `game`'s code wants the numbers its picture shows, in a match whose auto clips
    /// are on with `settings`.
    pub(crate) fn wants_counts(&self, game: &GameId, settings: &IntegrationSettings) -> bool {
        self.said.get(game).is_some_and(|said| said.wants_counts)
            && self.gate(game, settings) == MatchGate::Open
    }

    /// The fact of `kind` that `game`'s code states of the match it follows
    /// (`bsp_integration::GsiTracker::facet`), for the clips' facets (`crate::clips::facets`).
    pub(crate) fn facet(&self, game: &GameId, kind: FacetKind) -> Option<&str> {
        self.said.get(game)?.facet(kind)
    }

    /// The match `game`'s code follows, with its mode as the game declares it.
    fn match_of(&self, game: &GameId) -> Option<(&'static ModeDef, &SaidMatch)> {
        let seen = self.said.get(game)?.current.as_ref()?;
        Some((self.game(game)?.mode(&seen.mode)?, seen))
    }

    /// Whether the match of `game` lets its events become auto clips with `settings` (module doc,
    /// Matches and modes).
    fn gate(&self, game: &GameId, settings: &IntegrationSettings) -> MatchGate {
        if self.game(game).is_none_or(|game| game.modes.is_empty()) {
            return MatchGate::Open;
        }
        match self.match_of(game) {
            None => MatchGate::NoMatch,
            Some((mode, _)) if settings.auto_clips_in(game, mode) => MatchGate::Open,
            Some((mode, _)) => MatchGate::ModeOff(mode),
        }
    }

    /// The push game of `id`.
    fn game(&self, id: &GameId) -> Option<&'static Game> {
        self.games.iter().copied().find(|game| game.id == id.as_str())
    }

    /// Logs a new match of `game`'s tracker (module doc, Matches and modes).
    fn log_match(&mut self, game: &Game) {
        let id = game.game_id();
        let new = self.match_of(&id).map(|(_, seen)| (seen.mode_value.clone(), seen.map.clone()));
        let known = self.matches.get(&id);
        if new == known.map(|known| (known.mode_value.clone(), known.map.clone())) {
            return;
        }
        if self.matches.remove(&id).is_some_and(|last| last.asked && !last.is_read) {
            tracing::info!("{}: its picture's numbers were never read in the match", label(game));
        }
        let Some((mode_value, map)) = new else { return };
        tracing::info!("{}: match mode {mode_value}, map {map}", label(game));
        let new = MatchLog { mode_value, map, off_said: false, asked: false, is_read: false };
        self.matches.insert(id, new);
    }

    /// Whether the events of `game`'s current match may become auto clips with `settings`
    /// (module doc, Matches and modes).
    pub(crate) fn admits(&mut self, game: &GameId, settings: &IntegrationSettings) -> bool {
        match self.gate(game, settings) {
            MatchGate::Open => true,
            MatchGate::NoMatch => false,
            MatchGate::ModeOff(mode) => {
                if let Some(seen) = self.matches.get_mut(game).filter(|m| !m.off_said) {
                    seen.off_said = true;
                    tracing::info!(
                        "{}: auto clips are off in {}",
                        label_of(game),
                        mode.in_a_match.source()
                    );
                }
                false
            }
        }
    }

    /// The mode and the map of `game`'s current match while `settings` keep its auto clips off.
    pub(crate) fn mode_off(
        &self,
        game: &GameId,
        settings: &IntegrationSettings,
    ) -> Option<(&'static ModeDef, &str)> {
        match self.gate(game, settings) {
            MatchGate::ModeOff(mode) => {
                self.match_of(game).map(|(_, seen)| (mode, seen.map.as_str()))
            }
            MatchGate::Open | MatchGate::NoMatch => None,
        }
    }

    pub(crate) fn port_in_use(&self) -> Option<u16> {
        self.port_in_use
    }

    /// The arrival of `game`'s last payload in this run (module doc, Status).
    pub(crate) fn last_payload(&self, game: &GameId) -> Option<Timestamp> {
        self.heard.get(game).copied()
    }

    /// `game`, running since its sighting at `since`, when its installed push integration sent
    /// nothing in time at `now` (module doc, Silent); `None` while no game runs.
    pub(crate) fn silent(
        &self,
        game: Option<(&GameProfile, Timestamp)>,
        now: Timestamp,
    ) -> Option<GameId> {
        let (game, since) = game.filter(|(game, _)| game.has_source(GameSource::LocalApiPush))?;
        let file = self.installed.get(&game.id)?;
        let heard = self.heard.get(&game.id).is_some_and(|at| *at >= since);
        let working = self.port_in_use.is_none() && self.problem(&game.id).is_none();
        let quiet = working && !heard && now >= (since + SILENT_AFTER).max(file.at);
        quiet.then(|| game.id.clone())
    }

    /// What keeps the installed `game`'s push integration from working (module doc, Status).
    pub(crate) fn problem(&self, game: &GameId) -> Option<&str> {
        self.install_failures.get(game).or(self.failure.as_ref()).map(String::as_str)
    }

    /// Stops the listener (also at shutdown); the config files stay, so the games post again
    /// next time.
    pub(crate) fn stop(&mut self) {
        if let Some(listener) = self.listener.take() {
            listener.stop();
        }
    }

    /// Removes `game`'s file with `token`, the data folder's if it has one (module doc, Removed).
    fn remove(&mut self, game: &Game, token: Option<&str>) {
        let id = game.game_id();
        let installed = self.installed.remove(&id).map(|file| file.dir);
        let Some(token) = token else {
            self.removed.insert(id);
            return;
        };
        let dir = installed.or_else(|| find_config_dir(game));
        match dir.map(|dir| gsi_config::uninstall(&dir, token)) {
            Some(Err(error)) => {
                tracing::warn!("{}: the config file was not removed: {error}", label(game));
            }
            Some(Ok(())) | None => {
                self.removed.insert(id);
            }
        }
    }
}

/// Writes `game`'s config file into its folder and returns the folder.
fn install(game: &Game, port: u16, token: &str) -> Result<PathBuf, String> {
    let dir = find_config_dir(game).ok_or_else(|| t!("source.no_folder", game = game.name))?;
    gsi_config::install(game, &dir, port, token)
        .map_err(|e| t!("source.config", error = e.to_string()))?;
    Ok(dir)
}

/// `game`'s config folder in the Steam folder the registry names (`gsi_config::find_config_dir`).
fn find_config_dir(game: &Game) -> Option<PathBuf> {
    gsi_config::find_config_dir(game, &bsp_store::steam::steam_folder()?)
}

/// The token in the token file, made and stored on first use.
fn read_or_create_token(paths: &AppPaths) -> io::Result<String> {
    if let Some(token) = read_token(paths)? {
        return Ok(token);
    }
    let token = gsi_config::new_token()?;
    atomic::write(&paths.gsi_token_file(), token.as_bytes())?;
    Ok(token)
}

/// The token in the token file; `None` when there is none yet.
fn read_token(paths: &AppPaths) -> io::Result<Option<String>> {
    match std::fs::read_to_string(paths.gsi_token_file()) {
        Ok(text) if !text.trim().is_empty() => Ok(Some(text.trim().to_owned())),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use bsp_integration::{GsiDef, SaidEvent};
    use bsp_model::event::{BOOKMARK, EventDef};

    use super::*;
    use crate::test_kinds::Speaking;

    fn at(secs: i64) -> Timestamp {
        Timestamp::default() + TimeSpan::from_secs(secs)
    }

    fn cs2() -> GameId {
        GameId::new("cs2")
    }

    /// `gsi` hears the payload `body` of the registry's push game `id` at `at`.
    fn hear(gsi: &mut Gsi, id: &str, body: &str, at: Timestamp) {
        let id = GameId::new(id);
        let said = Speaking::default().pushed(id.as_str(), body.to_owned(), at);
        gsi.feed(&id, said, at, |_| {});
    }

    /// The silence on a fake clock (module doc, Silent): CS2 seen at 100 s unless the row says
    /// it is gone; its file written, a payload received, then asked at `now`.
    #[test]
    fn a_running_game_that_sends_nothing_is_silent_until_its_first_payload() {
        struct Row {
            name: &'static str,
            written: Option<i64>,
            payload: Option<i64>,
            runs: bool,
            now: i64,
            silent: bool,
        }
        let row = |name, written, payload, now, silent| Row {
            name,
            written,
            payload,
            runs: true,
            now,
            silent,
        };
        let rows = [
            row("installed before the game, inside the grace", Some(0), None, 159, false),
            row("installed before the game, the grace over", Some(0), None, 160, true),
            row("installed early in the game waits for the grace", Some(110), None, 159, false),
            row("installed early in the game, the grace over", Some(110), None, 160, true),
            row("installed late in the game is silent at once", Some(300), None, 300, true),
            row("a payload in time", Some(0), Some(104), 400, false),
            row("a payload late clears it", Some(0), Some(200), 200, false),
            row("a payload of the game's last run counts not", Some(0), Some(50), 160, true),
            row("the integration removed", None, None, 400, false),
            Row { runs: false, ..row("the game gone", Some(0), None, 400, false) },
        ];
        let catalog = bsp_games::catalog();
        let game = catalog.by_id(&cs2()).expect("CS2 is in the catalog");
        for row in rows {
            let mut gsi = Gsi::default();
            if let Some(secs) = row.written {
                let file = Written { dir: PathBuf::from("cfg"), port: 52_317, at: at(secs) };
                gsi.installed.insert(cs2(), file);
            }
            if let Some(secs) = row.payload {
                hear(&mut gsi, "cs2", "{}", at(secs));
            }
            let running = row.runs.then_some((game, at(100)));
            let expected = row.silent.then(cs2);
            assert_eq!(gsi.silent(running, at(row.now)), expected, "{}", row.name);
        }
    }

    #[test]
    fn a_failed_install_a_taken_port_and_a_removal_are_no_silence() {
        let catalog = bsp_games::catalog();
        let game = catalog.by_id(&cs2()).expect("CS2 is in the catalog");
        let running = Some((game, at(100)));
        let mut gsi = Gsi::default();
        let file = Written { dir: PathBuf::from("cfg"), port: 52_317, at: at(0) };
        gsi.installed.insert(cs2(), file);
        assert_eq!(gsi.silent(running, at(200)), Some(cs2()));
        gsi.port_in_use = Some(52_317);
        assert_eq!(gsi.silent(running, at(200)), None, "the taken port speaks instead");
        gsi.port_in_use = None;
        gsi.failure = Some("the GSI token file: denied".to_owned());
        assert_eq!(gsi.silent(running, at(200)), None, "the failure speaks instead");
        gsi.failure = None;
        let league = catalog.by_id(&GameId::new("league-of-legends")).unwrap();
        assert_eq!(gsi.silent(Some((league, at(100))), at(200)), None, "no push integration");

        // The user removes it; without a token file no game folder is looked at, and nothing is
        // written, so the folder stays absent.
        let root =
            std::env::temp_dir().join(format!("bsp-engine-gsi-silent-{}", std::process::id()));
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        let removed = IntegrationSettings::default();
        let fail = |what: &str, reason: String| panic!("{what}: {reason}");
        gsi.apply((&removed, at(200)), &paths, || |_: &'static Game, _: &str| true, fail);
        assert_eq!(gsi.silent(running, at(200)), None);
        assert!(!root.exists());
    }

    #[test]
    fn the_token_is_made_once_and_read_back() {
        let root = std::env::temp_dir().join(format!("bsp-engine-gsi-{}", std::process::id()));
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        assert_eq!(read_token(&paths).unwrap(), None);
        let first = read_or_create_token(&paths).unwrap();
        assert_eq!(read_or_create_token(&paths).unwrap(), first);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_installs_failure_speaks_before_the_listeners_and_the_last_payload_is_kept() {
        let dota = GameId::new("dota-2");
        let mut gsi = Gsi::default();
        assert_eq!(gsi.problem(&cs2()), None);
        gsi.failure = Some("the GSI token file: denied".to_owned());
        let missing = "Dota 2 was not found in a Steam library".to_owned();
        gsi.install_failures.insert(dota.clone(), missing.clone());
        assert_eq!(gsi.problem(&cs2()), Some("the GSI token file: denied"));
        assert_eq!(gsi.problem(&dota), Some(missing.as_str()));

        for secs in [3, 7] {
            hear(&mut gsi, "dota-2", "{}", Timestamp::from_hns(secs));
        }
        assert_eq!(gsi.last_payload(&dota), Some(Timestamp::from_hns(7)));
        assert_eq!(gsi.last_payload(&cs2()), None);
    }

    /// A CS2 match is logged once and its mode gates its events (module doc, Matches and modes).
    #[test]
    fn a_match_in_a_mode_kept_off_is_not_admitted_and_names_its_mode() {
        let mut gsi = Gsi::default();
        let settings = IntegrationSettings::default();
        assert!(!gsi.admits(&cs2(), &settings), "no match yet");
        let deathmatch = r#"{"provider":{"steamid":"76561198000000001"},
            "map":{"mode":"deathmatch","name":"de_mirage","phase":"live"}}"#;
        hear(&mut gsi, "cs2", deathmatch, at(1));
        assert!(!gsi.admits(&cs2(), &settings));
        let off = gsi.mode_off(&cs2(), &settings).map(|(mode, map)| (mode.key, map.to_owned()));
        assert_eq!(off, Some(("deathmatch", "de_mirage".to_owned())));
        assert!(gsi.matches.get(&cs2()).is_some_and(|log| log.off_said), "said once");
        assert!(gsi.admits(&GameId::new("dota-2"), &settings), "Dota 2 has no modes");

        let mut on = settings.clone();
        let mode = bsp_games::by_id(&cs2()).and_then(|game| game.mode("deathmatch"));
        on.set_auto_clips_in(&cs2(), mode.expect("a mode of CS2"), true);
        assert!(gsi.admits(&cs2(), &on), "the user allows it");
        hear(&mut gsi, "cs2", "{}", at(2));
        assert!(!gsi.admits(&cs2(), &on), "back in the menu");
    }

    /// A match in a mode the game does not declare, as another version of its add-on may say, is
    /// no match, and an event of a kind it does not declare is none.
    #[test]
    fn what_the_game_does_not_declare_counts_for_nothing() {
        let mut gsi = Gsi::default();
        let current = Some(SaidMatch { mode: "moon".to_owned(), ..SaidMatch::default() });
        let (lead, time) = (TimeSpan::ZERO, at(1));
        let event = |kind: &str| SaidEvent { kind: kind.to_owned(), value: 0, lead, time };
        let said =
            Said { events: vec![event("landing"), event("kill")], current, ..Said::default() };
        let mut heard = Vec::new();
        gsi.feed(&cs2(), said, at(1), |event| heard.push(event.kind.id()));
        assert_eq!(heard, ["kill"]);
        assert!(!gsi.admits(&cs2(), &IntegrationSettings::default()));
    }

    const fn mode(key: &'static str, label: &'static str, is_on: bool) -> ModeDef {
        let (label, switch) = (Text::plain(label), !matches!(key.as_bytes(), b"other"));
        ModeDef { key, label, in_a_match: label, on_by_default: is_on, switch }
    }

    static MODES: [ModeDef; 3] =
        [mode("ranked", "Ranked", true), mode("fun", "Fun", false), mode("other", "Other", true)];

    const fn game(id: &'static str, modes: &'static [ModeDef]) -> Game {
        let gsi = GsiDef {
            install_dir: id,
            config_dir: &["cfg"],
            config_dir_may_be_missing: false,
            launch_option: None,
            components: &["provider"],
        };
        Game { modes, events: KILLS, gsi: Some(gsi), ..Game::listed(id, id, &[], Some(1)) }
    }

    static KILL: EventDef = EventDef { id: "kill", ..BOOKMARK };
    const KILLS: &[&EventDef] = &[&KILL];
    static MODAL: Game = game("modal", &MODES);
    static PLAIN: Game = game("plain", &[]);
    static LISTED: Game = Game::listed("listed", "Listed", &[], None);

    /// A kill in a match of `mode`, or in none; how many kills came of it.
    fn kill(gsi: &mut Gsi, game: &Game, mode: Option<&str>) -> usize {
        let kill = SaidEvent { kind: "kill".into(), value: 0, lead: TimeSpan::ZERO, time: at(1) };
        let key = mode.unwrap_or_default().to_owned();
        let current = SaidMatch { mode: key.clone(), mode_value: key.clone(), map: "arena".into() };
        let current = mode.map(|_| current);
        let facets = mode.map(|_| (FacetKind::Mode, key)).into_iter().collect();
        let said = Said { events: vec![kill], current, facets, ..Said::default() };
        let mut count = 0;
        gsi.feed(&game.game_id(), said, at(1), |_| count += 1);
        count
    }

    fn pushing(games: &[&'static Game]) -> Gsi {
        Gsi { games: games.to_vec(), ..Gsi::default() }
    }

    static LANDING: EventDef = EventDef { id: "landing", ..BOOKMARK };
    static NEWER: Game = Game { events: &[&KILL, &LANDING], ..game("modal", &MODES) };
    static MOVED: Game = Game { gsi: PLAIN.gsi, steam_app_id: Some(2), ..game("modal", &MODES) };

    /// A new version of a push game's package: its kinds count for the next payload, on the same
    /// listener, until its Steam app or its config file is another.
    #[test]
    fn a_new_version_of_a_push_game_counts_from_the_next_payload_on() {
        let id = MODAL.game_id();
        let mut gsi = pushing(&[&MODAL]);
        gsi.installed.insert(id.clone(), Written { dir: "cfg".into(), port: 52_317, at: at(0) });
        let landings = |gsi: &mut Gsi| {
            let (lead, time) = (TimeSpan::ZERO, at(1));
            let landing = SaidEvent { kind: "landing".into(), value: 0, lead, time };
            let mut count = 0;
            let said = Said { events: vec![landing], ..Said::default() };
            gsi.feed(&id, said, at(1), |_| count += 1);
            count
        };
        assert_eq!(landings(&mut gsi), 0);
        assert!(!gsi.learn(&NEWER), "the listener goes on");
        assert_eq!((landings(&mut gsi), gsi.games.len()), (1, 1));
        assert!(gsi.installed.contains_key(&id), "the file says the same");
        assert!(gsi.learn(&MOVED), "its payloads name another app");
        assert!(!gsi.installed.contains_key(&id), "the file is written anew");
    }

    /// The gate's table: each mode with the default settings, a mode turned on, the mode without
    /// a switch, no match yet, and a game without modes.
    #[test]
    fn the_gate_opens_only_in_the_modes_the_owner_allows_and_never_before_a_match() {
        let modal = MODAL.game_id();
        let defaults = IntegrationSettings::default();
        let mut fun_on = IntegrationSettings::default();
        fun_on.set_auto_clips_in(&modal, &MODES[1], true);
        let rows = [
            ("ranked", &defaults, MatchGate::Open),
            ("fun", &defaults, MatchGate::ModeOff(&MODES[1])),
            ("fun", &fun_on, MatchGate::Open),
            ("other", &defaults, MatchGate::Open),
        ];
        let key = |gsi: &Gsi, game: &Game| gsi.match_of(&game.game_id()).map(|(mode, _)| mode.key);
        for (mode, settings, expected) in rows {
            let mut gsi = pushing(&[&MODAL, &PLAIN]);
            assert_eq!(gsi.gate(&modal, settings), MatchGate::NoMatch, "no match yet");
            assert_eq!(kill(&mut gsi, &MODAL, Some(mode)), 1);
            assert_eq!(gsi.gate(&modal, settings), expected, "{mode}");
            assert_eq!(key(&gsi, &MODAL), Some(mode));
        }
        let mut gsi = pushing(&[&MODAL, &PLAIN]);
        kill(&mut gsi, &MODAL, Some("fun"));
        kill(&mut gsi, &MODAL, None);
        assert_eq!(gsi.gate(&modal, &defaults), MatchGate::NoMatch, "the menu");
        assert_eq!(gsi.gate(&PLAIN.game_id(), &defaults), MatchGate::Open, "no modes");
        assert_eq!(key(&gsi, &PLAIN), None);
    }

    /// A payload counts only for its own game, and a game that does not push has none.
    #[test]
    fn a_payload_feeds_its_own_games_tracker_only() {
        let mut gsi = pushing(&[&MODAL, &PLAIN]);
        assert_eq!(kill(&mut gsi, &PLAIN, Some("ranked")), 1);
        assert!(gsi.match_of(&MODAL.game_id()).is_none(), "the other game's match");
        let mode = |game: &Game| gsi.facet(&game.game_id(), FacetKind::Mode);
        assert_eq!([mode(&MODAL), mode(&PLAIN), mode(&LISTED)], [None, Some("ranked"), None]);
        assert_eq!(kill(&mut pushing(&[&PLAIN]), &MODAL, Some("ranked")), 0);
        assert_eq!(kill(&mut pushing(&[&PLAIN]), &LISTED, Some("ranked")), 0, "it pushes nothing");
    }
}

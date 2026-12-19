//! The running games of a scan (pure): every game with a window. The engine's runs follow this
//! set, one replay buffer per running game, and decide among them which game holds the capture;
//! this module names the games and never ranks them.
//!
//! - **Candidates** are the watcher's (`watcher::candidate`): a listed or added game counts with
//!   any window; a remembered found game once its start check passed; a new store game, a
//!   program Windows' list names and an unknown program once the evidence proved their process
//!   (`crate::evidence`), also beside running games (an unknown program is judged only while no
//!   other game runs, so a full-screen video never becomes a game beside one), and its process
//!   keeps counting once seen, so it stays when it falls behind. A game seen before keeps its
//!   identity.
//! - **No tier between games.** Each game is sighted whatever is in front; how it was found
//!   travels in its sighting (`GameSighting::found`), so the engine can rank a game found by
//!   evidence below the others when it picks the holder.
//! - **The window of a game.** Among a game's windows the foreground one, then a window of the
//!   process seen before, then an unminimised one, then the window captured so far, then the
//!   larger.
//! - **Its processes.** Every process with a window that counted for a game maps to that game,
//!   so the focus poll (`GameWatcher::focus`) knows a second process of a game as that game.
//! - **Changes** (`track_all`). One [`WatchEvent::GameGone`] per game of the set before without
//!   a window now, then one [`WatchEvent::GameSeen`] per game that is new or whose window,
//!   monitor or elevation changed. Nothing is displaced: which game holds the capture is the
//!   engine's rule.
//! - **The set across scans** ([`RunningSet`]). The watcher keeps the set and its processes from
//!   scan to scan, also when its catalog changes, so the scan after a new catalog still reports a
//!   game that exited meanwhile as gone and reports no game again that stayed as it was. A game
//!   the new catalog switched off is no candidate any more and leaves as any game without a
//!   window does. A detected game the old catalog held and the new one does not (the user
//!   removed it) is gone at the next scan whatever its windows: it no longer keeps its windows as
//!   a game seen before, and if a window of it is sighted afresh it is a new game.
//!
//! Its table tests live beside the watcher's (`watcher_tests.rs`), on the same synthetic
//! windows.

use bsp_model::game::{GameCatalog, GameId};

use crate::watcher::{GameSighting, Scan, WatchEvent, candidate, sighting_of};

/// The running games of one scan (module doc).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Running {
    /// One sighting per game, in the order of the scan's windows.
    pub games: Vec<GameSighting>,
    /// Each process with a window that counted, and its game.
    pub processes: Vec<(u32, GameId)>,
}

/// The order of a game's windows (module doc, The window of a game): the larger key wins.
type WindowRank = (bool, bool, bool, bool, u64);

/// Every game with a window in `scan`; `before` is the set the scan before found (module doc).
pub(crate) fn running_games(
    catalog: &GameCatalog,
    scan: &Scan<'_>,
    before: &[GameSighting],
) -> Running {
    let picks = scan.windows.iter().filter_map(|w| {
        let image = scan.images.get(&w.pid)?;
        let seen = before.iter().find(|c| c.pid == w.pid);
        let pick = candidate(catalog, w, image, seen, scan.proven)?;
        Some((w, sighting_of(catalog, scan.title_of(w), w, image, pick)))
    });
    let mut ranked: Vec<(WindowRank, GameSighting)> = Vec::new();
    let mut processes: Vec<(u32, GameId)> = Vec::new();
    for (w, sighting) in picks {
        if !processes.iter().any(|(pid, _)| *pid == w.pid) {
            processes.push((w.pid, sighting.game.clone()));
        }
        let earlier = before.iter().find(|c| c.game == sighting.game);
        let rank = (
            w.foreground,
            earlier.is_some_and(|c| c.pid == w.pid),
            !w.minimized,
            earlier.is_some_and(|c| c.hwnd == w.hwnd),
            w.area,
        );
        match ranked.iter_mut().find(|(_, kept)| kept.game == sighting.game) {
            Some(kept) if kept.0 < rank => *kept = (rank, sighting),
            Some(_) => {}
            None => ranked.push((rank, sighting)),
        }
    }
    Running { games: ranked.into_iter().map(|(_, sighting)| sighting).collect(), processes }
}

/// Folds a scan's running games into the set so far and returns the changes (module doc,
/// Changes).
pub(crate) fn track_all(
    current: &mut Vec<GameSighting>,
    seen: Vec<GameSighting>,
) -> Vec<WatchEvent> {
    let gone = current.iter().filter(|c| !seen.iter().any(|s| s.game == c.game));
    let mut events: Vec<WatchEvent> =
        gone.map(|c| WatchEvent::GameGone { game: c.game.clone(), pid: c.pid }).collect();
    let changed = seen.iter().filter(|s| !current.contains(s));
    events.extend(changed.map(|s| WatchEvent::GameSeen(s.clone())));
    *current = seen;
    events
}

/// The running games the watcher keeps across scans (module doc, The set across scans).
#[derive(Debug, Default)]
pub(crate) struct RunningSet {
    /// The running games of the last scan, less the ones a new catalog forgot.
    games: Vec<GameSighting>,
    /// The processes of those games with a window in that scan, each with its game.
    processes: Vec<(u32, GameId)>,
    /// The games a new catalog no longer holds; the next scan reports them gone.
    forgotten: Vec<GameSighting>,
}

impl RunningSet {
    /// Folds one scan into the set and returns the changes: first a [`WatchEvent::GameGone`]
    /// per forgotten game, then [`track_all`]'s.
    pub(crate) fn apply(&mut self, catalog: &GameCatalog, scan: &Scan<'_>) -> Vec<WatchEvent> {
        let found = running_games(catalog, scan, &self.games);
        self.processes = found.processes;
        let forgotten = self.forgotten.drain(..);
        let mut events: Vec<WatchEvent> =
            forgotten.map(|f| WatchEvent::GameGone { game: f.game, pid: f.pid }).collect();
        events.extend(track_all(&mut self.games, found.games));
        events
    }

    /// The catalog changed from `old` to `new`: every running game `old` held and `new` does
    /// not leaves the set and is reported gone by the next [`RunningSet::apply`].
    pub(crate) fn catalog_changed(&mut self, old: &GameCatalog, new: &GameCatalog) {
        let dropped = |s: &GameSighting| holds(old, &s.game) && !holds(new, &s.game);
        let (forgotten, kept) = std::mem::take(&mut self.games).into_iter().partition(dropped);
        self.games = kept;
        let forgotten: Vec<GameSighting> = forgotten;
        self.processes.retain(|(_, game)| !forgotten.iter().any(|f| &f.game == game));
        self.forgotten.extend(forgotten);
    }

    /// The running games of the last scan.
    pub(crate) fn games(&self) -> &[GameSighting] {
        &self.games
    }

    /// The game of the process `pid`; `None` for a process the last scan did not see.
    pub(crate) fn game_of(&self, pid: u32) -> Option<GameId> {
        self.processes.iter().find(|(p, _)| *p == pid).map(|(_, game)| game.clone())
    }
}

/// Whether `catalog` holds the game `id`, listed, added or remembered, recorded or not.
fn holds(catalog: &GameCatalog, id: &GameId) -> bool {
    catalog.by_id(id).is_some() || catalog.detected().iter().any(|g| &g.id == id)
}

//! What the engine may see. The recorder's engine sees every process and lists the registry's
//! games (`bsp_games`, [`Scope::default`]). An engine a test starts may be limited to the processes the test
//! started and given games of its own (`Scope::only` and `Engine::start_scoped`, both for tests
//! only): an end-to-end check that registered its pattern window under THE FINALS' id would
//! find a running THE FINALS beside it and record it. Within a scope the watcher drops every other
//! process's windows before it chooses (`bsp_capture` module `watcher`, Process scope), so a game
//! beside the test is never sighted and gets no session, no capture and no replay buffer.
//!
//! **A game's integration** ([`Scope::integration`]) is the one lookup of what a game declares:
//! its event kinds, its sources, its HUD profile. The control thread asks the scope, never the
//! registry, so a test's game answers like a shipped one. A test game keeps an id of its own:
//! it either reads the integration of a registered game (`Scope::with_game`: the pattern
//! window that runs THE FINALS' HUD detector, so no registered id is borrowed) or brings an
//! integration no crate ships (`Scope::with_integration`: a game with kinds of its own).
//!
//! A test's scope may also set the block size of the replay buffer's SSD mode
//! (`Scope::with_ssd_block`, for tests only): the end-to-end check's pattern stream is about
//! 80 kB a second and fills one of the recorder's blocks (`crate::ring::spill`, `SSD_BLOCK`) in
//! 50 s, so with them its clips would lie in the ring's head block in RAM and never be read from
//! the ring file.
//!
//! **The focus** ([`Scope::focus`]): the running game in front, which moves the capture between
//! runs (`super::front`). The recorder's engine reads the desktop's foreground window through its
//! watcher (`GameWatcher::focus`). A test's engine never does: it reads the game a test script
//! puts in front (`Scope::with_focus`), and a scope limited to a test's processes without a
//! script sees no game in front.
//!
//! **Test stages** (`Scope::with_test_stages`, for tests only): a run's pipeline is a session
//! without threads on a ring the test fills (`TestStages`), so the control tests drive runs,
//! their holder and their clips through the real control and disk paths without a GPU.

use std::path::PathBuf;
#[cfg(test)]
use std::sync::{Arc, Mutex, PoisonError, Weak};

use bsp_capture::GameWatcher;
use bsp_integration::Game;
use bsp_model::game::{GameCatalog, GameId, GameProfile};
#[cfg(test)]
use bsp_model::time::TimeSpan;
use bsp_model::time::Timestamp;
use bsp_model::units::ByteSize;

#[cfg(test)]
use crate::ring::SharedRing;
use crate::ring::spill::SSD_BLOCK;

#[cfg(test)]
use super::live::Live;

/// The processes and games an engine sees (module doc).
#[derive(Default)]
pub(crate) struct Scope {
    /// The processes whose windows the watcher considers; `None` is every process.
    processes: Option<Vec<u32>>,
    /// Games listed after the registry's.
    games: Vec<GameProfile>,
    /// The integrations of the scope's own games, by the id each is listed under.
    integrations: Vec<(GameId, &'static Game)>,
    /// The scope's own games that read a registered game's integration, and which.
    reads: Vec<(GameId, GameId)>,
    /// SSD mode's block size in this engine's sessions; `None` is the recorder's.
    ssd_block: Option<ByteSize>,
    /// The game a test puts in front (module doc, The focus).
    #[cfg(test)]
    focus: Option<ScriptedFocus>,
    /// The runs' pipelines without threads (module doc, Test stages).
    #[cfg(test)]
    stages: Option<TestStages>,
}

impl Scope {
    /// The scope with SSD mode's blocks of `block` (module doc).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_ssd_block(mut self, block: ByteSize) -> Self {
        self.ssd_block = Some(block);
        self
    }

    /// SSD mode's block size in a session: the scope's, else the recorder's [`SSD_BLOCK`].
    pub(super) fn ssd_block(&self) -> ByteSize {
        self.ssd_block.unwrap_or(SSD_BLOCK)
    }

    /// A scope of `processes` and no games of its own.
    #[cfg(test)]
    pub(crate) fn only(processes: Vec<u32>) -> Self {
        Self { processes: Some(processes), ..Self::default() }
    }

    /// The scope with `game` listed; it reads the integration of the registered game
    /// `hud_game`: that game's event kinds and the HUD profile its screen rules load.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_game(mut self, game: GameProfile, hud_game: &str) -> Self {
        let hud = GameId::new(hud_game);
        assert!(bsp_games::by_id(&hud).is_some(), "a registered game");
        self.reads.push((game.id.clone(), hud));
        self.games.push(game);
        self
    }

    /// The scope with the game `integration` listed under its own id: a game no crate ships,
    /// with the kinds and sources it declares itself.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_integration(mut self, integration: &'static Game) -> Self {
        self.integrations.push((integration.game_id(), integration));
        self.games.push(integration.profile());
        self
    }

    /// The scope whose focus is the game `focus` names (module doc, The focus).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_focus(mut self, focus: ScriptedFocus) -> Self {
        self.focus = Some(focus);
        self
    }

    /// The scope whose runs start `stages` in place of their pipelines (module doc, Test
    /// stages).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_test_stages(mut self, stages: TestStages) -> Self {
        self.stages = Some(stages);
        self
    }

    /// The test stages a run starts in place of its pipeline (module doc, Test stages).
    #[cfg(test)]
    pub(super) fn stages(&self) -> Option<&TestStages> {
        self.stages.as_ref()
    }

    /// The running game in front at `now` (module doc, The focus): one read of the watcher's
    /// focus source, or of a test's script.
    pub(super) fn focus(
        &self,
        watcher: Option<&mut GameWatcher>,
        now: Timestamp,
    ) -> Option<GameId> {
        #[cfg(test)]
        if let Some(script) = &self.focus {
            return script.game();
        }
        // A watcher limited to processes never reads the real foreground.
        if self.processes.is_some() {
            return None;
        }
        watcher?.focus(now)
    }

    /// The game watcher over `catalog`, limited to the scope's processes, its evidence's decision
    /// log in `discovery_logs`.
    pub(super) fn watcher(&self, catalog: GameCatalog, discovery_logs: PathBuf) -> GameWatcher {
        GameWatcher::new(catalog)
            .only_processes(self.processes.clone())
            .with_evidence_log(discovery_logs)
    }

    /// The listed games: the registry's, then the scope's.
    pub(super) fn listed(&self) -> GameCatalog {
        let mut games = bsp_games::catalog().games().to_vec();
        games.extend(self.games.iter().cloned());
        GameCatalog::new(games)
    }

    /// The integration of `game` (module doc, A game's integration): the scope's own, else the
    /// registered game of that id; `None` for a game neither knows. Its HUD profile is the one
    /// the game's screen rules load.
    pub(super) fn integration(&self, game: &GameId) -> Option<&'static Game> {
        let own = self.integrations.iter().find(|(id, _)| id == game).map(|(_, own)| *own);
        own.or_else(|| {
            let read = self.reads.iter().find(|(id, _)| id == game);
            bsp_games::by_id(read.map_or(game, |(_, registered)| registered))
        })
    }
}

/// The game a test puts in front (module doc, The focus); clones share it.
#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub(crate) struct ScriptedFocus(Arc<Mutex<Option<GameId>>>);

#[cfg(test)]
impl ScriptedFocus {
    /// Puts `game` in front; `None` is a program that is no running game.
    pub(crate) fn set(&self, game: Option<&GameId>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = game.cloned();
    }

    fn game(&self) -> Option<GameId> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// The pipelines a test's runs start (module doc, Test stages): each start is a session without
/// threads on a ring of the run's replay buffer, 60 fps video; the test fills the rings of the
/// pipelines that run ([`TestStages::running`]), from their start or their last resume, and none
/// while parked. Clones share the starts.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct TestStages(Arc<Mutex<Vec<StageStart>>>);

/// One start of [`TestStages`]: the game, when its stages last began (`None` while parked), and
/// its ring while the run holds its buffer.
#[cfg(test)]
type StageStart = (GameId, Option<Timestamp>, Weak<SharedRing>);

#[cfg(test)]
impl TestStages {
    /// The pipeline of a run of `game` that starts at `now` with a replay buffer of `span`.
    pub(super) fn start(&self, game: &GameId, span: TimeSpan, now: Timestamp) -> Live {
        let ring = Arc::new(SharedRing::new(ByteSize::from_mib(64), span));
        let specs = crate::clips::timeline::SessionSpecs::default();
        specs.set_video(crate::clips::timeline::tests::video_spec(60));
        let mut starts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        starts.push((game.clone(), Some(now), Arc::downgrade(&ring)));
        Live::without_threads_from(ring, Arc::new(specs), now)
    }

    /// The stages on `ring` parked (`super::live`, Park): nothing fills it.
    pub(super) fn parked(&self, ring: &Arc<SharedRing>) {
        self.began(ring, None);
    }

    /// The stages on `ring` resumed at `now` (`super::live`, Resume): it fills from then on.
    pub(super) fn resumed(&self, ring: &Arc<SharedRing>, now: Timestamp) {
        self.began(ring, Some(now));
    }

    fn began(&self, ring: &Arc<SharedRing>, at: Option<Timestamp>) {
        let mut starts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let ring = Arc::downgrade(ring);
        if let Some(start) = starts.iter_mut().find(|(.., weak)| weak.ptr_eq(&ring)) {
            start.1 = at;
        }
    }

    /// The pipelines that run now, each with its game, when its stages last began and its ring.
    pub(crate) fn running(&self) -> Vec<(GameId, Timestamp, Arc<SharedRing>)> {
        let starts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let alive = |(game, at, ring): &StageStart| Some((game.clone(), (*at)?, ring.upgrade()?));
        starts.iter().filter_map(alive).collect()
    }

    /// How many pipelines of `game` started so far.
    pub(crate) fn starts(&self, game: &GameId) -> usize {
        let starts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        starts.iter().filter(|(started, ..)| started == game).count()
    }
}

#[cfg(test)]
#[path = "scope_tests.rs"]
mod tests;

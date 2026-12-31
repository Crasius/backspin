//! What changes outside of the host: the clips, and the games that run. A video nobody waits for
//! waits while one does ([`Core::hold`]).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::{Arc, PoisonError};

use backspin_contract::clip::{ClipId, Time};
use backspin_contract::link::{About, FromHost, ShownWall};
use backspin_contract::message::{Changed, GameRun, ToAddon, topic};
use backspin_contract::op::MediaOp;
use backspin_contract::{Blob, encode};
use bsp_ipc::ClientId;

use super::clients::show;
use super::operations::Doing;
use super::{Core, Event};
use crate::library::ClipsChanged;
use crate::manners::Stance;
use crate::runner::mail::Letter;
use crate::runner::walls::Wall;
use crate::work::{Cancel, Key};

/// The clips the host knows it was told of: as many as wait in the recorder.
const MOST_SAVED: usize = 128;

/// A clip the recorder named.
pub(super) struct Saved {
    clip: ClipId,
    /// Everybody who listens has heard of it.
    is_told: bool,
}

/// The word of a clip on its way to the add-ons that listen. Everybody who still has it to hear
/// holds it; the last one lets go of it once it ran, or failed, or is not there, and only then the
/// core hears that all of them were told. A turn that was cut off counts for nothing, so its word is
/// given back ([`Core::heard_of`]). A host that dies before that never says so, and the recorder tells
/// the next one: each hears of a clip at least once.
#[derive(Debug)]
pub(crate) struct Telling {
    pub(crate) clip: ClipId,
    pub(crate) events: Sender<Event>,
}

impl Drop for Telling {
    fn drop(&mut self) {
        // It fails only when the host ends.
        let _ending = self.events.send(Event::Told(self.clip));
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for clips and games")]
impl Core {
    /// Whether a game runs; one that closed only has its last clips written.
    fn is_playing(&self) -> bool {
        self.games.iter().any(|run| run.ended == Time::default())
    }

    /// Behaves as it has to beside a game, for a window or for nobody ([`crate::manners`]).
    pub(super) fn behave(&mut self) {
        let is_looked_at = self.clients.values().any(|own| own.is_window());
        let stance = match (self.is_playing(), is_looked_at) {
            (true, _) => Stance::BesideGame,
            (false, true) => Stance::Seen,
            (false, false) => Stance::Unseen,
        };
        if std::mem::replace(&mut self.stance, stance) != stance {
            (self.parts.behave)(stance);
        }
    }

    /// Makes a video nobody waits for, once no game runs.
    pub(super) fn hold(&mut self, key: Key, op: MediaOp) {
        if self.is_playing() {
            return self.doing(&key, Doing::Held(op));
        }
        let cancel = Arc::new(Cancel::default());
        self.doing(&key, Doing::Media(Arc::clone(&cancel), op.clone()));
        self.make(key, cancel, op);
    }

    /// A game began: videos nobody waits for stop, and begin again after it; or it ended.
    fn hold_all(&mut self) {
        let is_held = self.is_playing();
        let mut goes_on = Vec::new();
        for (key, own) in &mut self.open {
            match &own.doing {
                Doing::Media(cancel, op) if is_held => {
                    cancel.set();
                    own.doing = Doing::Held(op.clone());
                }
                Doing::Held(op) if !is_held => goes_on.push((key.clone(), op.clone())),
                _ => {}
            }
        }
        for (key, op) in goes_on {
            self.hold(key, op);
        }
    }

    pub(super) fn clips_changed(&mut self, changed: ClipsChanged) {
        let ClipsChanged { clips, is_ours, saved, telling } = changed;
        if is_ours {
            self.windows_hear(&FromHost::ClipsChanged(clips.clone()));
        }
        // Before the views: what was read of a clip, its input too, is forgotten with it.
        for up in self.addons.values().filter_map(|own| own.up.as_ref()) {
            if up.has_clips.load(Ordering::SeqCst) {
                up.mail.send(Letter::Message(ToAddon::Changed(Changed::Clips(clips.clone()))));
            }
        }
        // A view about one of them is asked again with the clips as they are now. One that waits
        // for the first reading of the clips sees them so anyway.
        let library = self.parts.shared.library.known().unwrap_or_default();
        let ids: HashSet<&ClipId> = clips.iter().collect();
        let has = |own: &[ClipId]| ids.is_empty() || own.iter().any(|id| ids.contains(id));
        let is_about = |about: &About| match about.itself() {
            About::Clip(id) | About::Frames { clip: id, .. } => has(&[*id]),
            About::Clips(ids) => has(ids),
            About::Library(game) => {
                clips.is_empty()
                    || clips
                        .iter()
                        .any(|id| library.get(*id).is_none_or(|held| held.clip.game == *game))
            }
            // Who asked for clips of the wall read them, and hears of it above.
            About::Wall
            | About::None
            | About::Whether(_)
            | About::Game(_)
            | About::Shown(_)
            | About::Own(_) => false,
        };
        self.ask_again(is_about);
        if let Some(id) = saved {
            self.publish(topic::CLIP_SAVED, &Blob(encode(&id)), telling.as_ref());
        }
    }

    /// Asks the open views anew that are about something of this.
    fn ask_again(&self, is_about: impl Fn(&About) -> bool) {
        for (view, open) in self.views.iter().filter(|(_, open)| is_about(&open.about)) {
            // One that does not run is asked when it starts.
            if let Some(up) = self.addons.get(&open.addon).and_then(|own| own.up.as_ref()) {
                up.mail.send(show(*view, open, true));
            }
        }
    }

    /// The wall shows something else.
    pub(super) fn wall_changed(&mut self, shown: ShownWall) {
        let wall = Arc::new(Wall { id: self.next_number(), shown });
        *self.parts.shared.wall.write().unwrap_or_else(PoisonError::into_inner) = wall;
        self.ask_again(|about| matches!(about, About::Wall));
    }

    /// The recorder wrote `clip` to `video`. It hears when everybody who listens was told
    /// ([`Telling`]), and says it again when its line ended before that: then the clip is on its way
    /// already, or was told of.
    pub(super) fn saved(&mut self, client: ClientId, clip: ClipId, video: PathBuf) {
        if let Some(own) = self.saved.iter().find(|own| own.clip == clip) {
            if own.is_told {
                self.send(client, &FromHost::Took(clip));
            }
            return;
        }
        self.saved.push_back(Saved { clip, is_told: false });
        if self.saved.len() > MOST_SAVED {
            self.saved.pop_front();
        }
        let events = self.parts.events.clone();
        self.parts.librarian.saved(Telling { clip, events }, video);
    }

    /// A turn of the add-on `id` with `letter`, the word of a clip, is over, and the core has read all it
    /// said in it. When that start is not the one that counts any more, nothing of it did: the next one
    /// hears of the clip, or, where nobody listens now, it was told.
    pub(super) fn heard_of(&mut self, id: &str, run: u64, letter: Letter) {
        if self.current(id, run).is_some() {
            return;
        }
        let Some(own) = self.addons.get(id) else { return };
        let listens = &own.package.setup.listens;
        if matches!(&letter, Letter::Event { topic, .. } if listens.contains(topic)) {
            self.wake(id, letter);
        }
    }

    /// Everybody who listens has heard of `clip`.
    pub(super) fn told_of(&mut self, clip: ClipId) {
        if let Some(own) = self.saved.iter_mut().find(|own| own.clip == clip) {
            own.is_told = true;
        }
        self.to_recorder(&FromHost::Took(clip));
    }

    /// A run is over when it leaves the list; what the recorder tells of one that goes on changes
    /// nothing but who is in front. Its end is told once the library has the clips it was told of
    /// before.
    pub(super) fn games_changed(&mut self, runs: Vec<GameRun>) {
        let is_in = |runs: &[GameRun], own: &GameRun| runs.iter().any(|run| run.id == own.id);
        let before = std::mem::replace(&mut self.games, runs);
        if before == self.games {
            return;
        }
        let shared = &self.parts.shared;
        shared.running.write().unwrap_or_else(PoisonError::into_inner).clone_from(&self.games);
        for mut run in before.iter().filter(|run| !is_in(&self.games, run)).cloned() {
            if run.ended == Time::default() {
                run.ended = self.parts.shared.world.wall();
            }
            self.ending.push(run.clone());
            let events = self.parts.events.clone();
            self.parts.librarian.after(move || {
                let _ending = events.send(Event::Over(run));
            });
        }
        let new = self.games.iter().filter(|run| !is_in(&before, run));
        let started: Vec<GameRun> = new.cloned().collect();
        for run in started {
            self.publish(topic::GAME_STARTED, &Blob(encode(&run)), None);
        }
        self.let_rest();
        self.behave();
        self.hold_all();
        self.everybody_hears(&ToAddon::Changed(Changed::Running));
    }

    /// The clips of a run are in the library.
    pub(super) fn over(&mut self, run: &GameRun) {
        self.publish(topic::GAME_ENDED, &Blob(encode(run)), None);
        self.ending.retain(|own| own.id != run.id);
        self.let_rest();
    }
}

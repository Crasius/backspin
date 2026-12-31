//! What the app knows before and while the add-on works: clips, settings, secrets, files, time.

use std::collections::VecDeque;

use backspin_contract::clip::{Clip, ClipId, Described, Span, Time};
use backspin_contract::message::{Changed, Ticket, ToAddon};
use backspin_contract::op::{Fault, FaultKind, HttpReply, Query, Track};
use backspin_contract::place::Content;
use backspin_contract::storage::{Plays, Storage, StorageState};
use backspin_contract::{Blob, decode, encode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::seen::names::{OrSay, not_there};
use super::{Op, Place, Subject, TestApp};
use crate::clips::Fact;
use crate::input::Input;
use crate::settings::Settings;
use crate::{Addon, input};

#[expect(clippy::multiple_inherent_impl, reason = "the app's part for what it knows")]
impl<T: Addon> TestApp<T> {
    /// Puts a clip into the library. One without an id or a time gets them.
    pub fn clip(&mut self, mut clip: Clip) -> ClipId {
        let mut clips = self.library.world.clips.borrow_mut();
        let count = clips.len() as u128 + 1;
        if clip.id == ClipId::default() {
            clip.id = ClipId(count);
        }
        if clip.created == Time::default() {
            clip.created = self.library.world.now.get();
        }
        let id = clip.id;
        clips.push(clip);
        drop(clips);
        self.library.world.changed();
        self.tell(ToAddon::Changed(Changed::Clips(vec![id])));
        id
    }

    /// The recorder saves a clip: it carries what the game says now, and the add-on hears of it.
    pub fn saves_clip(&mut self, mut clip: Clip) -> ClipId {
        let said = self.library.said.borrow().clone();
        clip.facts.extend(said);
        let id = self.clip(clip);
        self.event(&crate::event::ClipSaved(self.clip_now(id)));
        id
    }

    /// The words of the clips' moments and sessions ([`crate::clips::described`]); a kind that is
    /// not among them reads as its moments do.
    pub fn described(&mut self, described: Described) {
        self.library.world.described.replace(described);
        self.tell(ToAddon::Changed(Changed::Clips(Vec::new())));
    }

    /// Something else changes a clip: the user, the app, another add-on.
    pub fn edit(&mut self, id: ClipId, change: impl Fn(&mut Clip)) {
        self.library.change(&[id], change);
        self.tell(ToAddon::Changed(Changed::Clips(vec![id])));
    }

    /// The clip as it is now.
    pub fn clip_now(&self, id: ClipId) -> Clip {
        let clips = self.library.world.clips.borrow();
        clips.iter().find(|clip| clip.id == id).cloned().unwrap_or_default()
    }

    /// Puts something an add-on knows on a clip.
    pub fn fact<F: Fact>(&mut self, clip: ClipId, by: &str, fact: &F) {
        let (key, value) = (format!("{by}/{}", F::NAME), Blob(encode(fact)));
        self.library.change(&[clip], |clip| {
            clip.facts.insert(key.clone(), value.clone());
        });
        self.tell(ToAddon::Changed(Changed::Clips(vec![clip])));
    }

    /// Sets the clock. What sleeps until then goes on.
    pub fn now(&mut self, now: Time) {
        while let Some((due, ticket)) = self.next_awake(now) {
            self.library.world.now.set(due);
            self.open.retain(|(own, _)| *own != ticket);
            self.asleep.retain(|(_, own)| *own != ticket);
            self.tell(ToAddon::Done { ticket, result: Ok(Blob::default()) });
        }
        let before = self.library.world.now.replace(now);
        let day = |time: Time| {
            let there = time.0 + i64::from(self.library.world.offset.get()) * 60_000;
            there.div_euclid(24 * 60 * 60_000)
        };
        if day(before) != day(now) {
            self.tell(ToAddon::Changed(Changed::Day));
        }
    }

    /// Lets time pass: `app.passes(mins(5))`. What sleeps wakes in its turn.
    pub fn passes(&mut self, span: Span) {
        self.now(self.library.world.now.get() + span);
    }

    fn next_awake(&self, until: Time) -> Option<(Time, Ticket)> {
        self.asleep.iter().copied().filter(|(due, _)| *due <= until).min()
    }

    /// How far this PC's clock is ahead of UTC, in minutes. It is not, until a test says so.
    pub fn ahead_of_utc(&mut self, minutes: i32) {
        self.library.world.offset.set(minutes);
    }

    /// Every clip there is, the newest first.
    pub fn library(&self) -> Vec<Clip> {
        self.library.find(&Query::default())
    }

    /// What the add-on saved under a name, a `Saved` under that of its type.
    pub fn saved<V: DeserializeOwned>(&self, name: &str) -> Option<V> {
        self.library.saved.borrow().get(name).and_then(|value| decode(&value.0).ok())
    }

    /// Something was saved under a name by an earlier version.
    pub fn saved_before(&mut self, name: &str, value: &impl Serialize) {
        self.library.saved.borrow_mut().insert(name.to_owned(), Blob(encode(value)));
    }

    pub fn settings<S: Settings>(&mut self, settings: &S) {
        let settings = Blob(encode(settings));
        self.library.note_texts(&settings, true);
        self.library.settings.borrow_mut().insert(None, settings);
        self.tell(ToAddon::Changed(Changed::Settings));
    }

    /// What the user set for one game alone, beside [`settings`](Self::settings) for all of them.
    ///
    /// ```ignore
    /// app.settings_for("cs2", &Prefs { is_on: false, ..Prefs::default() });
    /// ```
    pub fn settings_for<S: Settings>(&mut self, game: &str, settings: &S) {
        let settings = Blob(encode(settings));
        self.library.settings.borrow_mut().insert(Some(game.to_owned()), settings);
        self.tell(ToAddon::Changed(Changed::Settings));
    }

    /// The user has entered this secret: `app.secret("webhook", "https://discord.com/api/x")`. An
    /// address in it has to be one the add-on may reach, as in the app.
    pub fn secret(&mut self, name: &str, value: &str) {
        self.library.give_secret(name, Some(value));
    }

    /// The next request is answered with this.
    pub fn answer_http(&mut self, status: u16, body: impl Into<Vec<u8>>) {
        let body = Blob(body.into());
        self.replies.push_back(HttpReply { status, headers: Vec::new(), body });
    }

    /// A file in a folder the add-on may read.
    pub fn file(&mut self, root: &str, path: &str, content: impl Into<Vec<u8>>) {
        let place = (root.to_owned(), path.to_owned());
        self.library.files.borrow_mut().insert(place, content.into());
    }

    /// What was recorded of the mouse and the keys in a clip, from its first to its last
    /// millisecond. The add-on finds it only with [`Permission::Input`].
    ///
    /// [`Permission::Input`]: backspin_contract::package::Permission::Input
    pub fn input(&mut self, clip: ClipId, about: input::About, whole: Input) {
        self.library.inputs.borrow_mut().insert(clip, (about, whole));
    }

    /// The sound of a clip's track, at 48,000 samples a second.
    pub fn sound(&mut self, clip: ClipId, track: Track, samples: Vec<f32>) {
        self.library.sounds.borrow_mut().push((clip, track, samples));
    }

    /// The sound of a clip's track: what a test gave it, or what the add-on wrote for a copy.
    pub fn sound_of(&self, clip: ClipId, track: Track) -> Vec<f32> {
        let sounds = self.library.sounds.borrow();
        let own = sounds.iter().find(|(id, own, _)| *id == clip && *own == track);
        own.map_or_default(|(_, _, samples)| samples.clone())
    }

    /// The folder the user picks when the add-on asks for one; until then they pick none.
    pub fn picks_folder(&mut self, folder: &str) {
        self.picked_folder = Some(folder.to_owned());
    }

    /// From here on these operations fail: `app.fails(|op| matches!(op, Op::Clips(_)))`.
    pub fn fails(&mut self, which: fn(&Op) -> bool) {
        self.refuses(which, FaultKind::Failed, "The test lets this fail");
    }

    /// The same for a reason the add-on tells apart: `Busy` while the user records.
    pub fn refuses(&mut self, which: impl Fn(&Op) -> bool + 'static, kind: FaultKind, text: &str) {
        self.refused.push((Box::new(which), Fault { kind, text: text.to_owned() }));
    }

    /// From here on these operations stay on their way, like a request to a slow server, until
    /// [`TestApp::goes_on`].
    ///
    /// ```ignore
    /// app.holds_up(|op| matches!(op, Op::Http(_)));
    /// app.page("song").click("Ask");
    /// assert!(app.page("song").sees("Asking .."));
    /// app.answer_http(200, SONG);
    /// app.goes_on();
    /// ```
    pub fn holds_up(&mut self, which: impl Fn(&Op) -> bool + 'static) {
        self.held_up.push(Box::new(which));
    }

    /// What was on its way is answered now, as the test says by now, and nothing is held up any
    /// more.
    pub fn goes_on(&mut self) {
        self.held_up.clear();
        let on_the_way = std::mem::take(&mut self.on_the_way);
        let ops: Vec<_> =
            self.open.extract_if(.., |(ticket, _)| on_the_way.contains(ticket)).collect();
        let mut next = VecDeque::new();
        for (ticket, op) in ops {
            self.answer(ticket, op, &mut next);
        }
        self.tell_all(next);
    }

    /// The user switches the add-on beside it off, also while it answers a call of this one.
    pub fn loses<U: Addon>(&mut self, other: TestApp<U>) {
        let gone = other.setup.provides.clone();
        self.loses_gifts_of(&other.id);
        drop(other);
        self.library.world.provided.borrow_mut().retain(|own| !gone.contains(own));
        let is_lost = |(_, interface): &mut (Ticket, String)| gone.contains(interface);
        let lost: Vec<_> = self.calls.extract_if(.., is_lost).collect();
        for (ticket, _) in lost {
            let text = "The add-on that does this stopped".to_owned();
            let result = Err(Fault { kind: FaultKind::Lost, text });
            self.tell(ToAddon::Done { ticket, result });
        }
    }

    /// The user, or another add-on, changes a clip.
    pub fn changes(&mut self, id: ClipId, change: impl Fn(&mut Clip)) {
        self.library.change(&[id], change);
        self.tell(ToAddon::Changed(Changed::Clips(vec![id])));
    }

    /// The clip of this title, to find one the add-on made.
    ///
    /// # Panics
    /// When there is none.
    #[track_caller]
    pub fn titled(&self, title: &str) -> ClipId {
        let clips = self.library();
        let own = clips.iter().find(|clip| clip.title == title);
        let all = clips.iter().map(|own| own.title.clone());
        own.or_say(|| not_there(&format!("no clip is called `{title}`"), all)).id
    }

    /// Something the add-on holds open ends by itself: an offer was fetched, the user stopped
    /// its recording.
    ///
    /// # Panics
    /// When it holds nothing like that.
    #[track_caller]
    pub fn ends(&mut self, which: impl Fn(&Op) -> bool) {
        let at = self.open.iter().position(|(_, op)| which(op));
        let at = at.expect("nothing like that is open");
        let (ticket, _) = self.open.remove(at);
        self.tell(ToAddon::Done { ticket, result: Ok(Blob::default()) });
    }

    /// What the user was asked so far: the titles of [`crate::app::confirm`], and the app's own
    /// question before clips go to a new place, `May clips go to {webhook}?`.
    pub fn questions(&self) -> &[String] {
        &self.questions
    }

    /// The user says no to every question from here on.
    pub fn says_no(&mut self) {
        self.says_no = true;
    }

    /// What public links to the clip play, as [`crate::storage::plays`] says it.
    pub fn links_play(&mut self, clip: ClipId, plays: Plays) {
        self.library.plays.borrow_mut().insert(clip, plays);
    }

    /// How the add-on's storage does, as [`crate::storage::state`] says it.
    pub fn storage_does(&mut self, state: StorageState) {
        *self.library.storage.borrow_mut() = Some(Box::new(state));
        self.tell(ToAddon::Changed(Changed::Storage));
    }

    /// Where the add-on's clips go; `None` while it is not set up.
    #[track_caller]
    pub fn storage(&mut self) -> Option<Storage> {
        match self.look(&Place::Storage, Subject::None) {
            Content::Storage(own) => Some(*own),
            _ => None,
        }
    }
}

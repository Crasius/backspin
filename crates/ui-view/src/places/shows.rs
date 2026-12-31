//! What stands open at a place: its view asked for, kept, answered to and closed again.

use std::sync::Arc;

use backspin_contract::decode;
use backspin_contract::link::{About, AddonState, Cause, Condition, ShownWall, ToHost};
use backspin_contract::message::ViewId;
use backspin_contract::place::{Content, Does, Place, Stands};
use backspin_contract::view::Value;

use super::open::{Key, Open, is_of, kept_name, subject};
use super::{Added, Places, Run, Standing};
use crate::limits::{self, Size};

#[expect(clippy::multiple_inherent_impl, reason = "what is shown is a topic of its own")]
impl Places {
    fn close(&self, key: &Key) {
        if let Some(open) = self.open.borrow_mut().remove(key) {
            self.keys.borrow_mut().remove(&open.view);
            self.link.send(ToHost::Hide(open.view));
        }
    }

    /// The user left the page with these places: an add-on hears of it now, and not when they are
    /// back on it.
    pub fn left(&self, places: &[Place]) {
        let added = self.added.borrow();
        let is_there = |(addon, contribution, _): &&Key| {
            added.iter().any(|own| {
                places.contains(&own.contribution.place)
                    && (&own.addon, &own.contribution.id) == (addon, contribution)
            })
        };
        self.close_all(|key, _| is_there(&key));
    }

    /// Closes all views that `are_it`. The add-on keeps what was in the one it hears of last, so that is
    /// the one the user saw last.
    pub(super) fn close_all(&self, are_it: impl Fn(&Key, &Open) -> bool) {
        let mut gone: Vec<(u64, ViewId, Key)> = {
            let open = self.open.borrow();
            let gone = open.iter().filter(|(key, open)| are_it(key, open));
            gone.map(|(key, open)| (open.asked_in, open.view, key.clone())).collect()
        };
        gone.sort_unstable_by_key(|(asked_in, view, _)| (*asked_in, *view));
        for (_, _, key) in gone {
            self.close(&key);
        }
    }

    pub(super) fn show_again(&self) {
        for (key, open) in self.open.borrow().iter() {
            self.ask_for(key, open);
        }
    }

    fn ask_for(&self, (addon, contribution, _): &Key, open: &Open) {
        let (addon, contribution) = (addon.clone(), contribution.clone());
        let (view, about) = (open.view, open.about.clone());
        self.link.send(ToHost::Show { view, addon, contribution, about });
    }

    /// Asks for the whole content of a view, once until it comes (module doc, Revisions). It is not
    /// closed for that: with it would go what its parts remember, and what they do would end.
    fn ask_again(&self, key: &Key, open: &mut Open) {
        open.revision = 0;
        if !std::mem::replace(&mut open.is_asked_again, true) {
            self.ask_for(key, open);
        }
    }

    pub(super) fn shown(&self, view: ViewId, revision: u64, bytes: &[u8]) -> bool {
        let keys = self.keys.borrow();
        let Some(key) = keys.get(&view) else { return false };
        let mut open = self.open.borrow_mut();
        let Some(open) = open.get_mut(key) else { return false };
        open.answers += 1;
        let has_acted = std::mem::take(&mut open.has_acted);
        // As before, with newer actions. After something the user did that is an answer too: what
        // they changed was not taken over.
        if bytes.is_empty() {
            if open.revision > 0 && open.revision + 1 == revision {
                open.revision = revision;
            } else {
                self.ask_again(key, open);
            }
            return has_acted;
        }
        let content = match decode::<Content>(bytes) {
            Ok(content) => content,
            Err(error) => {
                tracing::warn!(addon = key.0, contribution = key.1, %error, "a view does not read");
                self.ask_again(key, open);
                return false;
            }
        };
        if open.revision == 0 {
            open.first = revision;
        }
        open.revision = revision;
        open.is_asked_again = false;
        open.is_old = false;
        let is_refused = limits::content(&content).err();
        if let Some(name) = kept_name(key).filter(|_| is_of(&content, &key.2)) {
            self.kept.keep(&name, if is_refused.is_some() { &[] } else { bytes });
        }
        let content = match (is_refused, content) {
            (None, content) => content,
            // In an area what was there before stands then.
            (Some(why), Content::View(_)) if !self.replaces_something(key) => {
                tracing::warn!(addon = key.0, contribution = key.1, %why, "a view is not shown");
                limits::refused(&why, &self.name_of(&key.0))
            }
            (Some(why), _) => {
                tracing::warn!(addon = key.0, contribution = key.1, %why, "it is not shown");
                Content::Nothing
            }
        };
        open.size = size_of(&content);
        open.content = Some(Arc::new(content));
        !open.is_stretch()
    }

    /// The host is gone, and every run with it: what the add-ons said is of those.
    pub(super) fn end_all_runs(&self) {
        self.runs.borrow_mut().clear();
        self.open.borrow_mut().values_mut().for_each(Open::begins_anew);
    }

    /// The add-ons that stopped, are off or are gone from their run: what they said is that run's, and the
    /// next one is heard once it has answered itself.
    pub(super) fn end_runs(&self, addons: &[AddonState]) {
        let is_running = |own: &AddonState| own.is_on && !is_stopped(&own.condition);
        let runs = |id: &str| addons.iter().any(|own| own.package.id == id && is_running(own));
        self.runs.borrow_mut().retain(|id, _| runs(id));
        let has_ended = |id: &str| {
            let own = addons.iter().find(|own| own.package.id == id);
            own.is_some_and(|own| is_stopped(&own.condition))
        };
        self.forgets_last(has_ended);
        let mut open = self.open.borrow_mut();
        for (_, open) in open.iter_mut().filter(|((id, ..), _)| has_ended(id)) {
            open.begins_anew();
        }
    }

    /// Says where the view of `added` stands that was just asked for: how large it is, and whether
    /// the add-on has answered in this run.
    pub(super) fn settle_view(&self, added: &Added, at: &Standing<'_>) -> (Size, bool) {
        let key = (added.addon.clone(), added.contribution.id.clone(), subject(at.about));
        let mut open = self.open.borrow_mut();
        let Some(open) = open.get_mut(&key) else { return (Size::default(), false) };
        if open.root.as_deref() != at.root {
            open.root = at.root.map(str::to_owned);
        }
        (open.size, open.has_answered())
    }

    /// Whether the view of `key` stands around or instead of something.
    fn replaces_something(&self, (addon, contribution, _): &Key) -> bool {
        self.added.borrow().iter().any(|own| {
            (&own.addon, &own.contribution.id) == (addon, contribution)
                && own.contribution.stands != Stands::Beside
        })
    }

    /// What a view showed when the app ran last. One that does not read or is too large is thrown
    /// away: it would do the same at every start.
    fn kept(&self, key: &Key) -> Option<Arc<Content>> {
        let name = kept_name(key)?;
        let content = decode::<Content>(&self.kept.load(&name)?).ok();
        let content = content.filter(|content| limits::content(content).is_ok());
        if content.is_none() {
            self.kept.keep(&name, &[]);
        }
        content.filter(|content| is_of(content, &key.2)).map(Arc::new)
    }

    /// What a contribution shows for a subject: its last content, or nothing yet.
    pub fn show(&self, added: &Added, about: About) -> Option<Arc<Content>> {
        let key = (added.addon.clone(), added.contribution.id.clone(), about);
        if added.contribution.place == Place::ClipMenu {
            self.opens_menu(&key);
        }
        self.show_key(key)
    }

    /// What `added` has for the menu of `about` while that is closed, for the keys of its entries:
    /// it is asked, and heard until nobody calls this any more. When the menu opens it is asked
    /// once more.
    pub fn ahead(&self, added: &Added, about: About) -> Option<Arc<Content>> {
        self.show_key((added.addon.clone(), added.contribution.id.clone(), about))
    }

    /// Asks once more for a menu's entries when the menu opens while its view stands already: the
    /// add-on hears of every opening.
    fn opens_menu(&self, key: &Key) {
        let mut open = self.open.borrow_mut();
        let Some(open) = open.get_mut(key) else { return };
        let before = std::mem::replace(&mut open.menu_in, self.frame.get());
        if before + 1 < self.frame.get() {
            self.ask_for(key, open);
        }
    }

    /// Whether a contribution is there now, about this: one that decides it itself is asked, and is
    /// not there until it has said so about this very thing. What it said when the app or the add-on
    /// ran last holds until it says it anew, so a page does not leave under the user.
    pub fn stands(&self, added: &Added, about: &About) -> bool {
        if added.contribution.does != Does::Asks {
            return true;
        }
        let said = self.show(added, About::Whether(Box::new(about.clone())));
        said.is_some_and(|said| *said != Content::Nothing)
    }

    /// Whether `added` can have something about this now, for a place that says who is there before
    /// it asks them what. Here only the add-on's run of now counts.
    pub(crate) fn may_show(&self, added: &Added, about: &About) -> bool {
        if self.around().is_host_gone || self.is_stopped(&added.addon) || !self.stands(added, about)
        {
            return false;
        }
        let whether = About::Whether(Box::new(about.clone()));
        let key = (added.addon.clone(), added.contribution.id.clone(), subject(&whether));
        added.contribution.does != Does::Asks
            || self.open.borrow().get(&key).is_some_and(Open::has_answered)
    }

    /// The place of a view stands while the view itself is not drawn: it stays open if it was.
    pub(crate) fn keeps(&self, added: &Added, about: &About) {
        let key = (added.addon.clone(), added.contribution.id.clone(), subject(about));
        if let Some(open) = self.open.borrow_mut().get_mut(&key) {
            open.asked_in = self.frame.get();
        }
    }

    /// What `added` said about this last, while its view is open. Nobody is asked.
    pub fn known(&self, added: &Added, about: &About) -> Option<Arc<Content>> {
        let key = (added.addon.clone(), added.contribution.id.clone(), subject(about));
        let open = self.open.borrow();
        let open = open.get(&key).filter(|open| open.about == *about && !open.is_old)?;
        open.content.clone()
    }

    /// What an open sheet shows.
    pub fn show_sheet(&self, addon: &str, id: &str) -> Option<Arc<Content>> {
        self.show_key((addon.to_owned(), id.to_owned(), About::None))
    }

    fn show_key(&self, (addon, contribution, about): Key) -> Option<Arc<Content>> {
        let key = (addon, contribution, subject(&about));
        let mut all = self.open.borrow_mut();
        if let Some(open) = all.get_mut(&key) {
            let before = std::mem::replace(&mut open.asked_in, self.frame.get());
            if open.about != about {
                open.about = about;
                open.is_old |= before + 1 < open.asked_in;
                self.ask_for(&key, open);
            }
            return open.content.clone().filter(|_| !open.is_old);
        }
        self.views.set(self.views.get() + 1);
        let view = ViewId(self.views.get());
        let content = self.kept(&key);
        self.keys.borrow_mut().insert(view, key.clone());
        let open = Open {
            view,
            about,
            is_old: false,
            asked_in: self.frame.get(),
            menu_in: self.frame.get(),
            revision: 0,
            first: 0,
            size: content.as_deref().map(size_of).unwrap_or_default(),
            content: content.clone(),
            root: None,
            is_asked_again: false,
            answers: 0,
            done: 0,
            has_acted: false,
        };
        self.ask_for(&key, &open);
        all.insert(key, open);
        content
    }

    /// The user did something in a view that [`Places::show`] gave.
    pub fn act(&self, added: &Added, about: &About, action: u32, value: Value) {
        self.act_by(Cause::User, (added, about), action, value);
    }

    /// [`Self::act`] for whoever caused it. What the page does by itself leaves what the user picked
    /// before.
    pub fn act_by(
        &self,
        cause: Cause,
        (added, about): (&Added, &About),
        action: u32,
        value: Value,
    ) {
        let key = (added.addon.clone(), added.contribution.id.clone(), about.clone());
        if cause != Cause::Page {
            self.picked.set(None);
        }
        self.act_key(&key, action, value, cause);
    }

    pub fn act_in_sheet(&self, addon: &str, id: &str, action: u32, value: Value) {
        self.picked.set(None);
        self.act_key(&(addon.to_owned(), id.to_owned(), About::None), action, value, Cause::User);
    }

    /// Whether the add-on hears what the user does in a view now: it has answered in this run.
    pub fn hears(&self, added: &Added, about: &About) -> bool {
        let key = (added.addon.clone(), added.contribution.id.clone(), about.clone());
        self.open.borrow().get(&key).is_some_and(|open| open.revision > 0)
    }

    /// The run of the add-on that what a view shows is from; none where it is from before that, or the add-on
    /// does not run now. Whoever has a view do something asks this first.
    pub fn run_of(&self, added: &Added, about: &About) -> Option<Run> {
        let key = (added.addon.clone(), added.contribution.id.clone(), subject(about));
        let open = self.open.borrow();
        open.get(&key).filter(|open| open.has_answered() && !open.is_old)?;
        let next = || Run(self.last_run.replace(self.last_run.get() + 1));
        Some(*self.runs.borrow_mut().entry(key.0).or_insert_with(next))
    }

    /// Whether `run` goes on: the add-on has not stopped since, and the host is there.
    pub fn is_running(&self, run: Run) -> bool {
        self.runs.borrow().values().any(|own| *own == run)
    }

    fn act_key(&self, key: &Key, action: u32, value: Value, cause: Cause) {
        let mut open = self.open.borrow_mut();
        let Some(open) = open.get_mut(key) else { return };
        // What was kept from an earlier run has no actions until the add-on has answered.
        if open.revision > 0 {
            open.has_acted = true;
            let (view, revision) = (open.view, open.revision);
            self.link.send(ToHost::Act { view, revision, action, value, cause });
        }
    }

    /// A number that rises with every answer of the add-on in a view, and with every failure it
    /// reports: until then a control shows what the user made of it.
    pub fn answers(&self, added: &Added, about: &About) -> u64 {
        let key = (added.addon.clone(), added.contribution.id.clone(), about.clone());
        let answers = self.open.borrow().get(&key).map_or(0, |open| open.answers);
        answers + self.failures.borrow().get(&added.addon).copied().unwrap_or(0)
    }

    /// The add-on is done with something the user did in a view; whether that is one of ours.
    pub(super) fn is_done(&self, view: ViewId) -> bool {
        let keys = self.keys.borrow();
        let mut open = self.open.borrow_mut();
        let own = keys.get(&view).and_then(|key| open.get_mut(key));
        own.map(|own| own.done += 1).is_some()
    }

    /// A number that rises whenever the add-on is done with something the user did in a view: until
    /// then the middle of a drag waits.
    pub fn done_with(&self, added: &Added, about: &About) -> u64 {
        let key = (added.addon.clone(), added.contribution.id.clone(), about.clone());
        self.open.borrow().get(&key).map_or(0, |open| open.done)
    }

    /// What the wall shows by now, before anybody is asked about it ([`About::Wall`]) or runs for
    /// it. The host is told only of a change.
    pub fn wall_shows(&self, wall: ShownWall) {
        let mut told = self.wall.borrow_mut();
        if told.as_deref() != Some(&wall) {
            let wall = Box::new(wall);
            self.link.send(ToHost::Wall(wall.clone()));
            *told = Some(wall);
        }
    }

    /// Picks a contribution that runs: a menu entry, a command, a tool.
    pub fn run(&self, added: &Added, about: About) {
        self.picked.set(None);
        self.link.send(ToHost::Run(added.whose(about)));
    }
}

fn size_of(content: &Content) -> Size {
    match content {
        Content::View(node) => limits::size(node),
        _ => Size::default(),
    }
}

/// Whether an add-on that is on does not run: it crashed, or it cannot run at all.
pub(super) const fn is_stopped(own: &Condition) -> bool {
    matches!(own, Condition::Stopped(_) | Condition::Paused(_) | Condition::Cannot(_))
}

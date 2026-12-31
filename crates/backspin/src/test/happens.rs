//! What happens to the add-on: events, games, picks from a menu, other add-ons.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId, Time};
use backspin_contract::message::{Changed, GameRun, RunId, ToAddon, ViewId};
use backspin_contract::place::{Content, Contribution, Does, WallFilter};
use backspin_contract::view::{MenuEntry, Value};

use super::places::words_of;
use super::seen::names::{OrSay, not_there};
use super::{Place, Subject, TestApp, entry, topic_of};
use crate::Addon;
use crate::event::Event;
use crate::run;

#[expect(clippy::multiple_inherent_impl, reason = "the app's part for what happens")]
impl<T: Addon> TestApp<T> {
    pub fn event(&mut self, event: &impl Event) {
        let (topic, data) = (topic_of(event), event.write());
        self.tell(ToAddon::Event { topic, data });
    }

    /// What another add-on does with this one, over an interface it provides.
    ///
    /// ```ignore
    /// app.other(Tags.add(vec![clip], vec!["ace".into()])).unwrap();
    /// ```
    ///
    /// # Panics
    /// When it waits for something that never comes.
    #[track_caller]
    pub fn other<R: 'static>(
        &mut self,
        work: impl Future<Output = crate::Result<R>> + 'static,
    ) -> crate::Result<R> {
        let result = Rc::new(RefCell::new(None));
        let put = Rc::clone(&result);
        let work = async move {
            *put.borrow_mut() = Some(work.await);
            Ok(())
        };
        let entered = run::enter(&self.runtime);
        run::spawn("other", Some(Box::pin(work)));
        drop(entered);
        self.go_on();
        let result = result.borrow_mut().take();
        result.expect("the other add-on still waits")
    }

    /// A game closes while its last clips are still being written: it runs no more, and that it
    /// ended is told at [`TestApp::game_ends`]. The user can start it again before that.
    ///
    /// # Panics
    /// When the game does not run.
    #[track_caller]
    pub fn game_closes(&mut self, game: &str) {
        let now = self.library.world.now.get();
        let mut running = self.library.world.running.borrow_mut();
        let own = running.iter_mut().find(|run| run.game == game && run.ended == Time::default());
        own.or_say(|| format!("`{game}` does not run")).ended = now;
        drop(running);
        self.tell(ToAddon::Changed(Changed::Running));
    }

    /// The end of a game is told: of the run that closed before ([`TestApp::game_closes`]), else
    /// of the one that runs, which closes with this.
    ///
    /// # Panics
    /// When the game does not run.
    #[track_caller]
    pub fn game_ends(&mut self, game: &str) {
        let mut run = {
            let mut running = self.library.world.running.borrow_mut();
            let closed = |run: &GameRun| run.game == game && run.ended != Time::default();
            let at = running.iter().position(closed);
            let at = at.or_else(|| running.iter().position(|run| run.game == game));
            running.remove(at.or_say(|| format!("`{game}` does not run")))
        };
        if run.ended == Time::default() {
            run.ended = self.library.world.now.get();
        }
        self.event(&crate::event::GameEnded(run));
        self.tell(ToAddon::Changed(Changed::Running));
    }

    /// Does something with the add-on itself that no place leads to, or looks at what it holds:
    /// `app.addon(|counter| counter.count.get())`.
    pub fn addon<R>(&mut self, use_it: impl FnOnce(&T) -> R) -> R {
        let entered = run::enter(&self.runtime);
        let result = use_it(&crate::inject::<T>());
        drop(entered);
        self.go_on();
        result
    }

    /// Takes what was asked for outside a message.
    fn go_on(&mut self) {
        let entered = run::enter(&self.runtime);
        let answers = run::go_on();
        drop(entered);
        let mut next = VecDeque::new();
        for answer in answers {
            self.take(answer, &mut next);
        }
        self.tell_all(next);
    }

    pub fn game_starts(&mut self, game: &str) {
        self.runs += 1;
        let (game, game_name) = (game.to_owned(), game.to_owned());
        let started = self.library.world.now.get();
        let run = GameRun { id: RunId(self.runs), game, game_name, started, ..GameRun::default() };
        self.library.world.running.borrow_mut().insert(0, run.clone());
        self.event(&crate::event::GameStarted(run));
        self.tell(ToAddon::Changed(Changed::Running));
    }

    /// Picks an entry of a clip's menu, a command, a tool, by its title or its words for standing
    /// alone.
    ///
    /// # Panics
    /// When the add-on has none of that title.
    #[track_caller]
    pub fn pick(&mut self, title: &str, clips: impl IntoIterator<Item = ClipId>) {
        let runs = || self.adds().filter(|own| own.does == Does::Runs);
        let own = runs().find(|own| own.title == title || own.alone == title);
        let own = own.or_say(|| {
            not_there(
                &format!("`setup` adds nothing called `{title}` to pick"),
                runs().map(words_of),
            )
        });
        let clips: Vec<Clip> = clips.into_iter().map(|id| self.clip_now(id)).collect();
        let subject = if clips.is_empty() { Subject::None } else { Subject::Clips(clips) };
        let contribution = own.id.clone();
        self.tell(ToAddon::Run { contribution, subject });
    }

    /// Picks an entry from a menu the add-on makes for these clips (`clip_entries`).
    ///
    /// # Panics
    /// When it shows none of that name.
    #[track_caller]
    pub fn pick_entry(&mut self, label: &str, clips: impl IntoIterator<Item = ClipId>) {
        let (view, menu) = self.clip_menu(clips);
        self.choose(view, &menu, label);
    }

    /// The words of the menu the add-on makes for these clips; a group
    /// ([`Group::of`](crate::group::Group::of)) says those of its entries.
    #[track_caller]
    pub fn entries(&mut self, clips: impl IntoIterator<Item = ClipId>) -> Vec<String> {
        said(self.clip_menu(clips).1)
    }

    #[track_caller]
    fn clip_menu(&mut self, clips: impl IntoIterator<Item = ClipId>) -> (ViewId, Vec<MenuEntry>) {
        let clips = clips.into_iter().map(|id| self.clip_now(id)).collect();
        let view = self.show(&Place::ClipMenu, None, Subject::Clips(clips));
        let menu = match self.shown.get(&view) {
            Some((_, Content::Menu(entries))) => entries.clone(),
            _ => Vec::new(),
        };
        (view, menu)
    }

    /// Picks an entry from the menu of a group on the wall.
    ///
    /// # Panics
    /// When there is no such group or entry.
    #[track_caller]
    pub fn pick_in_group(&mut self, game: &str, key: &str, label: &str) {
        let view = self.show(&Place::Wall, None, self.on_the_wall(game));
        let menu = match self.shown.get(&view) {
            Some((_, Content::Groups(groups))) => {
                groups.iter().find(|group| group.key == key).map(|group| group.menu.clone())
            }
            _ => None,
        };
        self.choose(view, &menu.or_say(|| format!("no group `{key}`")), label);
    }

    #[track_caller]
    fn choose(&mut self, view: ViewId, menu: &[MenuEntry], label: &str) {
        let action = entry(menu, label);
        let action = action
            .or_say(|| not_there(&format!("no entry is called `{label}`"), said(menu.to_vec())));
        let revision = self.shown.get(&view).map_or(0, |(revision, _)| *revision);
        self.tell(ToAddon::Act { view, revision, action, value: Value::None });
    }

    /// Uses a button above the wall while it shows these clips, narrowed so.
    ///
    /// # Panics
    /// When the add-on has none of that title, or the app would not show it: it needs a filter.
    #[track_caller]
    pub fn use_tool(
        &mut self,
        title: &str,
        filter: WallFilter,
        clips: impl IntoIterator<Item = ClipId>,
    ) {
        let setup = self.setup();
        let is_it = |own: &&Contribution| own.place == Place::WallTool && own.title == title;
        let own = setup.contributions.iter().find(is_it);
        let own = own.or_say(|| format!("`setup` adds no tool called `{title}`"));
        let is_there = !own.needs_filter || filter != WallFilter::default();
        assert!(is_there, "`{title}` is not there without a filter");
        let subject = Subject::Wall(self.library.wall(filter, clips.into_iter().collect()));
        self.tell(ToAddon::Run { contribution: own.id.clone(), subject });
    }

    /// Another add-on works in the app from now on, in this version. What `setup` needs is there by
    /// itself, and so is a [`neighbour`](Self::neighbour); what it goes well with is not.
    ///
    /// ```ignore
    /// assert!(!app.page("notes").sees("Collect"));
    /// app.has_addon("organise", "1.0");
    /// assert!(app.page("notes").sees("Collect"));
    /// ```
    ///
    /// # Panics
    /// When `setup` says nothing of it: then the add-on never hears of it.
    #[track_caller]
    pub fn has_addon(&mut self, addon: &str, version: &str) {
        self.other_is(addon, Some(version.to_owned()));
    }

    /// The other add-on is off or uninstalled from now on. That the add-on itself rests when it needs
    /// that one is up to Backspin: here it goes on.
    ///
    /// # Panics
    /// When `setup` says nothing of it.
    #[track_caller]
    pub fn loses_addon(&mut self, addon: &str) {
        self.other_is(addon, None);
    }

    #[track_caller]
    fn other_is(&mut self, addon: &str, version: Option<String>) {
        assert!(
            self.setup.other(addon).is_some(),
            "`setup` does not name `{addon}`: write app.goes_with(\"{addon}\", \"1.0\", \"to ..\")"
        );
        self.library.versions.borrow_mut().insert(addon.to_owned(), version);
        self.tell(ToAddon::Changed(Changed::Addons));
    }

    /// Hears that `other` is in the app, when it says anything of that one.
    pub(super) fn meets(&mut self, other: &str) {
        if self.setup.other(other).is_some() {
            self.tell(ToAddon::Changed(Changed::Addons));
        }
    }
}

fn said(entries: Vec<MenuEntry>) -> Vec<String> {
    let words = |entry: MenuEntry| {
        let is_group = entry.label.is_empty() && entry.group.is_some();
        if is_group { said(entry.entries) } else { vec![entry.label] }
    };
    entries.into_iter().flat_map(words).collect()
}

//! What the add-on shows at each place.

use std::collections::VecDeque;
use std::rc::Rc;

use backspin_contract::Blob;
use backspin_contract::clip::{Clip, ClipId};
use backspin_contract::drawing::Drawing;
use backspin_contract::message::{ToAddon, ViewId};
use backspin_contract::op::Query;
use backspin_contract::place::{Card, Content, Contribution, Group, Mark};
use backspin_contract::view::Node;

use super::seen::names::{OrSay, not_there};
use super::{Around, Op, Place, Shown, Subject, TestApp};
use crate::Addon;
use crate::run::is_about_the_same;

/// What the user calls it, or its id where it has no words.
pub(super) fn words_of(own: &Contribution) -> String {
    let all = [&own.title, &own.alone, &own.id];
    all.into_iter().find(|own| !own.is_empty()).cloned().unwrap_or_default()
}

#[expect(clippy::multiple_inherent_impl, reason = "the app's part for its places")]
impl<T: Addon> TestApp<T> {
    #[track_caller]
    pub(super) fn show(&mut self, place: &Place, title: Option<&str>, subject: Subject) -> ViewId {
        let contribution = self.name_of(place, title);
        self.open_view(contribution, subject)
    }

    /// The name of what `setup` adds to a place, by its title or its id where there are several.
    #[track_caller]
    fn name_of(&self, place: &Place, title: Option<&str>) -> String {
        let own = self.adds().find(|own| {
            own.place == *place && title.is_none_or(|title| own.title == title || own.id == title)
        });
        let own = own.or_say(|| {
            let all = self.adds().filter(|own| own.place == *place).map(words_of);
            match title {
                Some(title) => {
                    not_there(&format!("`setup` adds nothing called `{title}` to {place:?}"), all)
                }
                None => format!("`setup` adds nothing to {place:?}"),
            }
        });
        own.id.clone()
    }

    /// The view of a contribution about something. What is open already is that one, as in the app;
    /// only a clip's menu asks once more each time it opens.
    pub(super) fn open_view(&mut self, contribution: String, subject: Subject) -> ViewId {
        let is_it = |(_, (name, about)): &(&ViewId, &(String, Subject))| {
            *name == contribution && is_about_the_same(about, &subject)
        };
        let open = self.subjects.iter().find(is_it).map(|(view, _)| *view);
        let Some(view) = open else { return self.new_view(contribution, subject) };
        let is_menu = |own: &Contribution| own.id == contribution && own.place == Place::ClipMenu;
        if self.setup.contributions.iter().any(is_menu) {
            self.tell(ToAddon::Show { view, contribution, subject });
        }
        view
    }

    fn new_view(&mut self, contribution: String, subject: Subject) -> ViewId {
        self.views += 1;
        let view = ViewId(self.views);
        self.subjects.insert(view, (contribution.clone(), subject.clone()));
        self.tell(ToAddon::Show { view, contribution, subject });
        view
    }

    /// Shows a place, takes what it says and closes it again.
    #[track_caller]
    pub(super) fn look(&mut self, place: &Place, subject: Subject) -> Content {
        self.look_at(place, None, subject)
    }

    #[track_caller]
    fn look_at(&mut self, place: &Place, title: Option<&str>, subject: Subject) -> Content {
        let view = self.new_view(self.name_of(place, title), subject);
        let content = self.shown.remove(&view).map(|(_, content)| content);
        self.subjects.remove(&view);
        self.tell(ToAddon::Hide(view));
        content.unwrap_or_default()
    }

    /// What is on the screen gets its clips as they are now, as the app does it.
    pub(super) fn fresh_subjects(&mut self, next: &mut VecDeque<ToAddon>) {
        let library = Rc::clone(&self.library);
        let now = |clip: &Clip| {
            library.world.clips.borrow().iter().find(|own| own.id == clip.id).cloned()
        };
        for (view, (contribution, subject)) in &mut self.subjects {
            let new = match &*subject {
                Subject::Clip(clip) => now(clip).map(|clip| Subject::Clip(Box::new(clip))),
                Subject::Clips(clips) => {
                    Some(Subject::Clips(clips.iter().filter_map(now).collect()))
                }
                Subject::Library { game, .. } => {
                    let query = Query { game: Some(game.clone()), ..Query::default() };
                    Some(Subject::Library { game: game.clone(), clips: library.find(&query) })
                }
                _ => None,
            };
            if let Some(new) = new.filter(|new| new != subject) {
                *subject = new.clone();
                let (view, contribution) = (*view, contribution.clone());
                next.push_back(ToAddon::Show { view, contribution, subject: new });
            }
        }
    }

    /// Opens a page by its id or its title.
    #[track_caller]
    pub fn page(&mut self, id: &str) -> Shown<'_, T> {
        let view = self.show(&Place::Page, Some(id), Subject::None);
        Shown { app: Around::Test(self), view }
    }

    /// Opens a page of the settings the add-on draws itself, by its title.
    #[track_caller]
    pub fn settings_page(&mut self, title: &str) -> Shown<'_, T> {
        let view = self.show(&Place::Settings, Some(title), Subject::None);
        Shown { app: Around::Test(self), view }
    }

    /// Opens a clip in the player and looks at the panel beside it.
    #[track_caller]
    pub fn player_panel(&mut self, clip: ClipId) -> Shown<'_, T> {
        let clip = Box::new(self.clip_now(clip));
        self.place(&Place::PlayerPanel, Subject::Clip(clip))
    }

    /// Opens a clip in the player and looks at the part of its details beside it.
    #[track_caller]
    pub fn player_details(&mut self, clip: ClipId) -> Shown<'_, T> {
        let clip = Box::new(self.clip_now(clip));
        self.place(&Place::PlayerDetails, Subject::Clip(clip))
    }

    /// The user leaves a place, as when they close the player: `app.leaves(&Place::PlayerDetails)`.
    pub fn leaves(&mut self, place: &Place) {
        let setup = self.setup();
        let is_there = |id: &String| {
            setup.contributions.iter().any(|own| own.place == *place && own.id == *id)
        };
        let gone = self.subjects.iter().filter(|(_, (own, _))| is_there(own));
        for view in gone.map(|(view, _)| *view).collect::<Vec<_>>() {
            self.subjects.remove(&view);
            self.shown.remove(&view);
            self.tell(ToAddon::Hide(view));
        }
    }

    /// Looks at what stands in the details of a clip beside the wall.
    #[track_caller]
    pub fn clip_details(&mut self, clip: ClipId) -> Shown<'_, T> {
        let clip = Box::new(self.clip_now(clip));
        self.place(&Place::Details, Subject::Clip(clip))
    }

    /// Whether the page is in the navigation now ([`crate::setup::AddedPage::when`]).
    #[track_caller]
    pub fn has_page(&mut self, id: &str) -> bool {
        let view = self.show(&Place::Page, Some(id), Subject::Whether(Box::default()));
        !matches!(self.shown.get(&view), Some((_, Content::Nothing)))
    }

    /// Whether a page of the settings, by its title, stands there now ([`when`](crate::setup::More::when)).
    #[track_caller]
    pub fn has_settings_page(&mut self, title: &str) -> bool {
        let view = self.show(&Place::Settings, Some(title), Subject::Whether(Box::default()));
        !matches!(self.shown.get(&view), Some((_, Content::Nothing)))
    }

    /// Any other place that shows a view:
    /// `app.place(&Place::GameSettings, Subject::Game("cs2".into()))`.
    #[track_caller]
    pub fn place(&mut self, place: &Place, subject: Subject) -> Shown<'_, T> {
        let view = self.show(place, None, subject);
        Shown { app: Around::Test(self), view }
    }

    /// What this add-on puts into the places that `view` of another one opens; `None` where it
    /// draws nothing.
    ///
    /// ```ignore
    /// let page = league.page("matches").tree().clone();
    /// assert!(tips.fills(&page).unwrap().sees("Buy boots"));
    /// ```
    #[track_caller]
    pub fn fills(&mut self, view: &Node) -> Option<Shown<'_, T>> {
        let setup = self.setup();
        let filled = view.regions().into_iter().find(|(name, _)| {
            setup.contributions.iter().any(|own| own.place == Place::Region((*name).to_owned()))
        });
        let (name, about) = filled?;
        let (place, about) = (Place::Region(name.to_owned()), Subject::Own(about.clone()));
        let view = self.show(&place, None, about);
        let draws = matches!(self.shown.get(&view), Some((_, Content::View(_))));
        draws.then_some(Shown { app: Around::Test(self), view })
    }

    /// The sheet that is open.
    ///
    /// # Panics
    /// When none is.
    #[track_caller]
    pub fn sheet(&mut self) -> Shown<'_, T> {
        let open = self.open.iter().rev().find_map(|(_, op)| match op {
            Op::Sheet { id, .. } => Some(id.clone()),
            _ => None,
        });
        let contribution = open.expect("no sheet is open");
        let view = self.open_view(contribution, Subject::None);
        Shown { app: Around::Test(self), view }
    }

    /// The user closes the sheet.
    pub fn close_sheet(&mut self) {
        let at = self.open.iter().rposition(|(_, op)| matches!(op, Op::Sheet { .. }));
        if let Some(at) = at {
            let (ticket, _) = self.open.remove(at);
            self.tell(ToAddon::Done { ticket, result: Ok(Blob::default()) });
        }
    }

    /// How the clips of a game stand on the wall.
    #[track_caller]
    pub fn wall(&mut self, game: &str) -> Vec<Group> {
        let walls = self.setup.contributions.iter().filter(|own| own.place == Place::Wall);
        let fits = walls.filter(|own| own.game.as_deref().is_none_or(|own| own == game));
        // One for this game alone goes before one for every game.
        let own = fits.max_by_key(|own| own.game.is_some()).map(|own| own.id.clone());
        self.wall_as(&own.or_say(|| format!("`setup` arranges no wall of `{game}`")), game)
    }

    /// The same with an arrangement picked by its title.
    #[track_caller]
    pub fn wall_as(&mut self, title: &str, game: &str) -> Vec<Group> {
        match self.look_at(&Place::Wall, Some(title), self.on_the_wall(game)) {
            Content::Groups(groups) => groups,
            _ => Vec::new(),
        }
    }

    /// What stands over `clips` where they are not the whole of their group.
    #[track_caller]
    pub fn wall_part(&mut self, clips: impl IntoIterator<Item = ClipId>) -> Vec<Group> {
        let clips = clips.into_iter().map(|clip| self.clip_now(clip)).collect();
        match self.look(&Place::Wall, Subject::Clips(clips)) {
            Content::Groups(groups) => groups,
            _ => Vec::new(),
        }
    }

    pub(super) fn on_the_wall(&self, game: &str) -> Subject {
        let clips = self.library.find(&Query { game: Some(game.to_owned()), ..Query::default() });
        Subject::Library { game: game.to_owned(), clips }
    }

    /// The clips a line of the rail puts on the wall, by its key in
    /// [`shows`](crate::view::View::shows).
    #[track_caller]
    pub fn rail_clips(&mut self, key: impl ToString) -> Vec<ClipId> {
        match self.look(&Place::Rail, Subject::Shown(key.to_string())) {
            Content::Clips { clips, .. } => clips,
            _ => Vec::new(),
        }
    }

    /// What the add-on says on a clip's card.
    #[track_caller]
    pub fn card(&mut self, clip: ClipId) -> Option<Card> {
        let subject = Subject::Clips(vec![self.clip_now(clip)]);
        match self.look(&Place::Card, subject) {
            Content::Cards(cards) => cards.into_iter().next(),
            _ => None,
        }
    }

    /// The moments the add-on puts on a clip's timeline.
    #[track_caller]
    pub fn moments(&mut self, clip: ClipId) -> Vec<Mark> {
        let subject = Subject::Clip(Box::new(self.clip_now(clip)));
        match self.look(&Place::Moments, subject) {
            Content::Marks(marks) => marks,
            _ => Vec::new(),
        }
    }

    /// The marks in the lane of this title under a clip's timeline.
    #[track_caller]
    pub fn lane(&mut self, title: &str, clip: ClipId) -> Vec<Mark> {
        let subject = Subject::Clip(Box::new(self.clip_now(clip)));
        match self.look_at(&Place::Lane, Some(title), subject) {
            Content::Marks(marks) => marks,
            _ => Vec::new(),
        }
    }

    /// Frames of an overlay.
    #[track_caller]
    pub fn frames(&mut self, subject: Subject) -> Vec<Drawing> {
        match self.look(&Place::Overlay, subject) {
            Content::Frames(frames) => frames,
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::setup::Setup;
    use crate::state::State;
    use crate::view::{View, item};

    thread_local! {
        /// How often the rail was drawn.
        static DRAWN: Cell<u32> = const { Cell::new(0) };
    }

    /// One line whose clips the rail itself says, by what stands in it when it is drawn.
    #[derive(Default)]
    struct Lines {
        first: State<u32>,
    }

    impl Addon for Lines {
        fn setup(app: &mut Setup<Self>) {
            app.rail("Lines", Self::rail);
        }
    }

    impl Lines {
        fn rail(&self) -> View {
            DRAWN.set(DRAWN.get() + 1);
            let first = ClipId(self.first.get().into());
            item("Best", ()).shows("best", "Best", move || [first])
        }

        fn next(&self) {
            self.first.update(|own| *own += 1);
        }
    }

    #[test]
    fn a_line_on_the_wall_follows_its_rail_and_draws_it_no_second_time() {
        let mut app = TestApp::<Lines>::new();
        let line = || Subject::Shown("best".to_owned());
        let clips = |first| Content::Clips { key: "best".to_owned(), clips: vec![ClipId(first)] };
        let alone = app.place(&Place::Rail, line()).view;
        assert_eq!((&app.shown[&alone].1, DRAWN.get()), (&clips(0), 1), "without a rail");
        app.leaves(&Place::Rail);

        app.place(&Place::Rail, Subject::None);
        let line = app.place(&Place::Rail, line()).view;
        assert_eq!((&app.shown[&line].1, DRAWN.get()), (&clips(0), 2));
        app.addon(Lines::next);
        assert_eq!((&app.shown[&line].1, DRAWN.get()), (&clips(1), 3));
    }
}

//! The table of contents of an add-on: what it adds, and where.
//!
//! Type `app.` in [`crate::Addon::setup`] and the editor lists every place there is.
//!
//! ```ignore
//! fn setup(app: &mut Setup<Self>) {
//!     app.wall("league-of-legends", "By match", Self::match_of, Self::heading);
//!     app.card(Self::card).game("league-of-legends");
//!     app.page("matches", "Matches", Self::page).icon(Icon::TROPHY);
//!     app.clip_menu("Open match", Self::open);
//!     app.on(Self::clip_saved);
//! }
//! ```
//!
//! A method that shows a view returns a [`View`] or an `Option` of one: `None` leaves the place
//! as if the add-on were not there.

use std::collections::BTreeMap;
use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId, Moment, Span};
use backspin_contract::drawing::Drawing;
use backspin_contract::op::Track;
use backspin_contract::package::{Permission, Theme, Wish};
use backspin_contract::place::{
    Badge, Card, Content, Contribution, Does, NamedPicture, Place, Subject, WallFilter,
};
use backspin_contract::view::{Icon, Kind, Node, Picture, Tone};
use backspin_contract::{Blob, name_of, package};

use crate::action::{Action, Handler, Task};
use crate::event::Event;
use crate::interface::{Asked, Provide};
use crate::region::{self, Fills};
use crate::run::Calling;
use crate::settings::Settings;
use crate::storage::{STORAGE, Storage};
use crate::view::{Entry, IntoView, View, clip_of, entries};

type Drawn<T> = Rc<dyn Fn(&Rc<T>, &Subject, &mut Vec<Handler>) -> Content>;
type Stands<T> = Rc<dyn Fn(&T) -> bool>;
type Runs<T> = Rc<dyn Fn(Rc<T>, Subject) -> Option<Task>>;
type Heard<T> = Rc<dyn Fn(Rc<T>, &Blob) -> Option<Task>>;
type Served<T> = Rc<dyn Fn(Rc<T>, Asked) -> Option<Calling>>;

/// One thing that was added.
pub(crate) struct Added<T> {
    pub(crate) contribution: Contribution,
    /// Whether the add-on gave its id, so none is made from its handler.
    has_own_id: bool,
    /// Its method, `Glow::details`, for a message to the author; empty for a closure.
    pub(crate) method: String,
    pub(crate) drawn: Option<Drawn<T>>,
    /// Whether it is there now ([`AddedPage::when`]).
    pub(crate) stands: Option<Stands<T>>,
    pub(crate) runs: Option<Runs<T>>,
}

/// What an add-on adds. See the module.
pub struct Setup<T> {
    pub(crate) added: Vec<Added<T>>,
    pub(crate) heard: Vec<(&'static str, Heard<T>)>,
    pub(crate) served: Vec<(&'static str, Served<T>)>,
    pub(crate) says: package::Setup,
}

/// What was just added, to say more about it.
pub struct More<'a>(&'a mut Contribution, &'a mut bool);

#[expect(clippy::return_self_not_must_use, reason = "each says its word on the entry itself")]
impl<'a> More<'a> {
    fn of<T>(added: &'a mut Vec<Added<T>>, new: Added<T>) -> Self {
        let at = added.len();
        added.push(new);
        #[expect(clippy::indexing_slicing, reason = "the entry pushed a line above")]
        let new = &mut added[at];
        Self(&mut new.contribution, &mut new.has_own_id)
    }

    /// One of the app's icons.
    pub fn icon(self, icon: Icon) -> Self {
        self.0.icon = Some(icon);
        self
    }

    /// Only for this game: its clips, its page in the settings.
    pub fn game(self, game: &str) -> Self {
        self.0.game = Some(game.to_owned());
        self
    }

    /// Its key, `Ctrl+Shift+M`. The user can change it.
    pub fn key(self, key: &str) -> Self {
        self.0.key = Some(key.to_owned());
        self
    }

    /// What it does, by a name that stays. Entries of the add-on with the same one are one thing
    /// to the user and share one key, which one of them says; the key the user chose stays with the
    /// name. Without it that name is the entry's id.
    pub fn action(self, name: &str) -> Self {
        self.0.action = Some(name.to_owned());
        self
    }

    /// The submenu it stands in; entries of several add-ons can share one.
    pub fn submenu(self, name: &str) -> Self {
        self.0.submenu = Some(name.to_owned());
        self
    }

    /// Before others when lower; zero says nothing.
    pub fn order(self, order: i32) -> Self {
        self.0.order = order;
        self
    }

    /// Where a layer smaller than the picture stands until the user moves it: across and down, from
    /// 0 (left, top) to 1 (right, bottom). `stands(1.0, 0.0)` is the top right corner.
    pub fn stands(self, across: f32, down: f32) -> Self {
        self.0.stands = Some([across, down]);
        self
    }

    /// Only for clips whose video lies on this PC.
    pub fn needs_video(self) -> Self {
        self.0.needs_video = true;
        self
    }

    /// Only for clips with this track of sound: `.needs_track(Track::Microphone)`.
    pub fn needs_track(self, track: Track) -> Self {
        self.0.needs_track = Some(track);
        self
    }

    /// A layer that draws from the clip's recorded mouse and keys: only for clips that have them.
    pub fn needs_input(self) -> Self {
        self.0.needs_input = true;
        self
    }

    /// A wall tool that is only there while the user narrows the wall with the filter, for one
    /// that works with [`OnWall::filter`].
    pub fn needs_filter(self) -> Self {
        self.0.needs_filter = true;
        self
    }

    /// The name the app keeps the user's choices about it under. Without one it is made from the
    /// place, the method and the game if it has one, `clip-menu-send`; give it one before you rename the method, or when
    /// the handler is a closure.
    pub fn id(self, id: &str) -> Self {
        id.clone_into(&mut self.0.id);
        *self.1 = true;
        self
    }
}

/// A page that was just added, to say more about it.
pub struct AddedPage<'a, T>(&'a mut Added<T>);

#[expect(clippy::return_self_not_must_use, reason = "each says its word on the page itself")]
impl<T> AddedPage<'_, T> {
    /// One of the app's icons.
    pub fn icon(self, icon: Icon) -> Self {
        self.0.contribution.icon = Some(icon);
        self
    }

    /// Opens it from every page: `Ctrl+Shift+A`. The user can change it.
    pub fn key(self, key: &str) -> Self {
        self.0.contribution.key = Some(key.to_owned());
        self
    }

    /// Before others when lower; zero says nothing.
    pub fn order(self, order: i32) -> Self {
        self.0.contribution.order = order;
        self
    }

    /// Only in the navigation while this is so, for a page that has nothing to show at first. It
    /// is asked again when something it read changes: a value of the add-on, clips, settings.
    ///
    /// ```ignore
    /// app.page("matches", "Matches", Self::page).when(Self::has_matches);
    /// ```
    pub fn when(self, stands: impl Fn(&T) -> bool + 'static) -> Self {
        self.0.contribution.does = Does::Asks;
        self.0.stands = Some(Rc::new(stands));
        self
    }
}

/// What the handler of a menu entry on clips can take: one [`Clip`], then the entry is only
/// there for one, or a `Vec<Clip>` for a selection of any size. A wall tool can take [`OnWall`].
pub trait Picked: 'static {
    #[doc(hidden)]
    const IS_ONE: bool;
    #[doc(hidden)]
    fn picked(clips: Vec<Clip>, filter: WallFilter) -> Option<Self>
    where
        Self: Sized;
}

/// The clips the wall shows and how the user narrowed it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OnWall {
    pub clips: Vec<Clip>,
    pub filter: WallFilter,
}

impl Picked for OnWall {
    const IS_ONE: bool = false;
    fn picked(clips: Vec<Clip>, filter: WallFilter) -> Option<Self> {
        Some(Self { clips, filter })
    }
}

impl Picked for Clip {
    const IS_ONE: bool = true;
    fn picked(clips: Vec<Clip>, _: WallFilter) -> Option<Self> {
        clips.into_iter().next()
    }
}

impl Picked for Vec<Clip> {
    const IS_ONE: bool = false;
    fn picked(clips: Vec<Clip>, _: WallFilter) -> Option<Self> {
        Some(clips)
    }
}

impl<T: 'static> Setup<T> {
    pub(crate) fn new() -> Self {
        let (added, heard, served) = (Vec::new(), Vec::new(), Vec::new());
        Self { added, heard, served, says: package::Setup::default() }
    }

    /// What is for one game is called after it too, from the first game on: when the same method
    /// serves a second one, the user's choices about the first still hold.
    pub(crate) fn name_by_game(&mut self) {
        for added in self.added.iter_mut().filter(|added| !added.has_own_id) {
            let own = &mut added.contribution;
            if let Some(game) = &own.game {
                own.id = format!("{}-{game}", own.id);
            }
        }
    }

    fn show(
        &mut self,
        name: Name,
        place: Place,
        title: impl Into<String>,
        drawn: impl Fn(&Rc<T>, &Subject, &mut Vec<Handler>) -> Content + 'static,
    ) -> More<'_> {
        let mut added = Added::new(name, place, title);
        added.drawn = Some(Rc::new(drawn));
        More::of(&mut self.added, added)
    }

    fn do_it(
        &mut self,
        name: Name,
        place: Place,
        title: impl Into<String>,
        runs: impl Fn(Rc<T>, Subject) -> Option<Task> + 'static,
    ) -> More<'_> {
        let mut added = Added::new(name, place, title);
        added.runs = Some(Rc::new(runs));
        More::of(&mut self.added, added)
    }

    fn view<V: IntoView>(
        &mut self,
        name: Name,
        place: Place,
        title: impl Into<String>,
        view: impl Fn(&T) -> V + 'static,
    ) -> More<'_> {
        self.show(name, place, title, move |this, _, handlers| shown(view(this), handlers))
    }

    // The window.

    /// A page with an entry in the navigation.
    pub fn page<V: IntoView>(
        &mut self,
        id: &str,
        title: &str,
        view: impl Fn(&T) -> V + 'static,
    ) -> AddedPage<'_, T> {
        let at = self.added.len();
        self.view(given(id, &view), Place::Page, title, view);
        #[expect(clippy::indexing_slicing, reason = "the page added a line above")]
        AddedPage(&mut self.added[at])
    }

    /// Something to do from the command search, and by a key: `.key("Ctrl+M")`.
    pub fn command<M>(&mut self, title: &str, action: impl Action<T, (), M>) -> More<'_> {
        self.do_it(named(&action), Place::Command, title, move |this, _| action.start(this, ()))
    }

    /// A small word or icon in the window's head.
    pub fn status<V: IntoView>(&mut self, view: impl Fn(&T) -> V + 'static) -> More<'_> {
        self.view(named(&view), Place::Status, "", view)
    }

    /// A step of the first start.
    pub fn first_start<V: IntoView>(
        &mut self,
        title: &str,
        view: impl Fn(&T) -> V + 'static,
    ) -> More<'_> {
        self.view(named(&view), Place::FirstStart, title, view)
    }

    // The wall.

    /// Puts the clips of a game into groups on the wall: `key` says where a clip belongs, or
    /// nowhere, `heading` what stands over the clips of one key, the newest first. It gets the
    /// clips that really stand under it: fewer than the group has while a filter is on.
    ///
    /// ```ignore
    /// app.wall("league-of-legends", "By match", Self::match_of, Self::heading);
    ///
    /// fn match_of(&self, clip: &Clip) -> Option<String> {
    ///     clip.fact::<Match>().map(|own| own.id)
    /// }
    /// fn heading(&self, clips: &[&Clip]) -> Heading { .. }
    /// ```
    pub fn wall<K: ToString>(
        &mut self,
        game: &str,
        title: &str,
        key: impl Fn(&T, &Clip) -> Option<K> + 'static,
        heading: impl Fn(&T, &[&Clip]) -> Heading + 'static,
    ) -> More<'_> {
        self.every_wall(title, key, heading).game(game)
    }

    /// [`Setup::wall`] for every game there is; the user picks it game by game.
    pub fn every_wall<K: ToString>(
        &mut self,
        title: &str,
        key: impl Fn(&T, &Clip) -> Option<K> + 'static,
        heading: impl Fn(&T, &[&Clip]) -> Heading + 'static,
    ) -> More<'_> {
        self.show(named(&key), Place::Wall, title, move |this, subject, handlers| {
            let (Subject::Library { clips, .. } | Subject::Clips(clips)) = subject else {
                return Content::Nothing;
            };
            let groups = grouped(clips, |clip| key(this, clip).map(|key| key.to_string()));
            let groups = groups.into_iter().map(|(key, clips)| {
                let heading = heading(this, &clips);
                let clips = clips.iter().map(|clip| clip.id).collect();
                heading.into_group(key, clips, handlers)
            });
            Content::Groups(groups.collect())
        })
    }

    /// Above the wall while its game is picked: `.game("..")` says which.
    pub fn wall_head<V: IntoView>(&mut self, view: impl Fn(&T, &str) -> V + 'static) -> More<'_> {
        self.show(named(&view), Place::WallHead, "", move |this, subject, handlers| match subject {
            Subject::Game(game) => shown(view(this, game), handlers),
            _ => Content::Nothing,
        })
    }

    /// Above the wall while it shows what a view of this add-on put there: the method gets the
    /// key it said in [`View::shows`].
    pub fn shown_head<V: Into<Option<View>>>(
        &mut self,
        view: impl Fn(&T, &str) -> V + 'static,
    ) -> More<'_> {
        self.show(named(&view), Place::ShownHead, "", move |this, subject, handlers| {
            let Subject::Shown(key) = subject else { return Content::Nothing };
            let view: Option<View> = view(this, key).into();
            view.map_or(Content::Nothing, |view| Content::View(view.into_node(handlers)))
        })
    }

    /// What a clip's card says: badges, a line, a small picture.
    pub fn card<C: Into<Option<CardFace>>>(
        &mut self,
        card: impl Fn(&T, &Clip) -> C + 'static,
    ) -> More<'_> {
        self.show(named(&card), Place::Card, "", move |this, subject, _| {
            let Subject::Clips(clips) = subject else { return Content::Nothing };
            let faces = clips.iter().filter_map(|clip| {
                let face: CardFace = card(this, clip).into()?;
                Some(Card { clip: clip.id, ..face.0 })
            });
            Content::Cards(faces.collect())
        })
    }

    /// A section of the list on the left of the wall.
    pub fn rail<V: IntoView>(&mut self, title: &str, view: impl Fn(&T) -> V + 'static) -> More<'_> {
        self.view(named(&view), Place::Rail, title, view)
    }

    /// A button above the wall. The handler gets the clips that are shown, or [`OnWall`] with the
    /// user's filter beside them.
    pub fn wall_tool<A: Picked, M>(
        &mut self,
        title: &str,
        action: impl Action<T, A, M>,
    ) -> More<'_> {
        self.with_clips(Place::WallTool, title, action)
    }

    /// An entry in a clip's menu. A handler that takes one [`Clip`] makes an entry for one clip,
    /// one that takes a `Vec<Clip>` also stands there for a selection.
    pub fn clip_menu<A: Picked, M>(
        &mut self,
        title: &str,
        action: impl Action<T, A, M>,
    ) -> More<'_> {
        self.with_clips(Place::ClipMenu, title, action)
    }

    /// Entries in a clip's menu that depend on the clips; an empty list shows nothing.
    pub fn clip_entries(
        &mut self,
        title: &str,
        make: impl Fn(&T, &[Clip]) -> Vec<Entry> + 'static,
    ) -> More<'_> {
        let more =
            self.show(named(&make), Place::ClipMenu, title, move |this, subject, handlers| {
                match subject {
                    Subject::Clips(clips) => Content::Menu(entries(make(this, clips), handlers)),
                    _ => Content::Nothing,
                }
            });
        more.0.does = Does::Asks;
        more
    }

    /// A part of a clip's details beside the wall.
    pub fn clip_details<V: IntoView>(
        &mut self,
        title: &str,
        view: impl Fn(&T, &Clip) -> V + 'static,
    ) -> More<'_> {
        self.about_clip(Place::Details, title, view)
    }

    /// An entry in the menu of a day or a group on the wall, for all its clips.
    pub fn group_menu<M>(&mut self, title: &str, action: impl Action<T, Vec<Clip>, M>) -> More<'_> {
        self.with_clips(Place::GroupMenu, title, action)
    }

    fn with_clips<A: Picked, M>(
        &mut self,
        place: Place,
        title: &str,
        action: impl Action<T, A, M>,
    ) -> More<'_> {
        let more = self.do_it(named(&action), place, title, move |this, subject| {
            let (clips, filter) = match subject {
                Subject::Clips(clips) | Subject::Library { clips, .. } => {
                    (clips, WallFilter::default())
                }
                Subject::Wall { clips, filter } => (clips, filter),
                Subject::Clip(clip) => (vec![*clip], WallFilter::default()),
                _ => Default::default(),
            };
            action.start(this, A::picked(clips, filter)?)
        });
        more.0.one_clip = A::IS_ONE;
        more
    }

    // The player.

    /// A panel beside the player.
    pub fn player_panel<V: IntoView>(
        &mut self,
        title: &str,
        view: impl Fn(&T, &Clip) -> V + 'static,
    ) -> More<'_> {
        self.about_clip(Place::PlayerPanel, title, view)
    }

    fn about_clip<V: IntoView>(
        &mut self,
        place: Place,
        title: &str,
        view: impl Fn(&T, &Clip) -> V + 'static,
    ) -> More<'_> {
        self.show(named(&view), place, title, move |this, subject, handlers| {
            clip_of(subject).map_or(Content::Nothing, |clip| shown(view(this, clip), handlers))
        })
    }

    /// More moments on the player's timeline, or more words about those there: a [`Mark`] of the
    /// same kind and time as one of the clip's gives it a name and what shows while the pointer
    /// rests on it.
    pub fn moments(&mut self, make: impl Fn(&T, &Clip) -> Vec<Mark> + 'static) -> More<'_> {
        self.on_timeline(named(&make), Place::Moments, "", make)
    }

    /// A lane of its own under the timeline.
    pub fn lane(
        &mut self,
        title: &str,
        make: impl Fn(&T, &Clip) -> Vec<Mark> + 'static,
    ) -> More<'_> {
        self.on_timeline(named(&make), Place::Lane, title, make)
    }

    fn on_timeline(
        &mut self,
        name: Name,
        place: Place,
        title: &str,
        make: impl Fn(&T, &Clip) -> Vec<Mark> + 'static,
    ) -> More<'_> {
        self.show(name, place, title, move |this, subject, handlers| {
            let Some(clip) = clip_of(subject) else { return Content::Nothing };
            let marks = make(this, clip).into_iter().map(|mark| mark.into_mark(handlers));
            Content::Marks(marks.collect())
        })
    }

    /// A layer over the picture, in the player and in an export. The method paints one frame;
    /// it is called ahead of time, never while the app draws. A drawing as large as the frame
    /// covers the picture; the user moves and sizes a smaller one, which first stands where
    /// `.stands(1.0, 0.0)` says.
    pub fn overlay(
        &mut self,
        id: &str,
        title: &str,
        paint: impl Fn(&T, &Clip, Frame) -> Drawing + 'static,
    ) -> More<'_> {
        self.show(given(id, &paint), Place::Overlay, title, move |this, subject, _| {
            let Subject::Frames { clip, size, from, step_us, count } = subject else {
                return Content::Nothing;
            };
            let step = i64::from(*step_us);
            #[expect(clippy::cast_precision_loss, reason = "a picture's size in points")]
            let [width, height] = size.map(|own| own as f32);
            let frames = (0..i64::from(*count)).map(|at| {
                let at = Span(from.0 + at * step / 1000);
                paint(this, clip, Frame { at, width, height })
            });
            Content::Frames(frames.collect())
        })
    }

    // Settings and the tray.

    /// A page of settings, drawn from a struct with `#[derive(Settings)]`.
    pub fn settings<S: Settings>(&mut self) {
        self.says.settings.extend(S::fields());
    }

    /// A page of the settings the add-on draws itself.
    pub fn settings_page<V: IntoView>(
        &mut self,
        title: &str,
        view: impl Fn(&T) -> V + 'static,
    ) -> More<'_> {
        self.view(named(&view), Place::Settings, title, view)
    }

    /// A part of a game's page in the settings.
    pub fn game_settings<V: IntoView>(
        &mut self,
        title: &str,
        view: impl Fn(&T, &str) -> V + 'static,
    ) -> More<'_> {
        self.show(named(&view), Place::GameSettings, title, move |this, subject, handlers| {
            match subject {
                Subject::Game(game) => shown(view(this, game), handlers),
                _ => Content::Nothing,
            }
        })
    }

    /// A row of the quick settings.
    pub fn quick<V: IntoView>(
        &mut self,
        title: &str,
        view: impl Fn(&T) -> V + 'static,
    ) -> More<'_> {
        self.view(named(&view), Place::Quick, title, view)
    }

    /// An entry in the recorder's tray menu.
    pub fn tray<M>(&mut self, title: &str, action: impl Action<T, (), M>) -> More<'_> {
        self.do_it(named(&action), Place::Tray, title, move |this, _| action.start(this, ()))
    }

    /// A place that keeps clips elsewhere ([`crate::storage`]), one for each add-on. The method says
    /// where it is, or `None` while the user has not set it up, and is asked again when a setting
    /// changes. Clips go there while no window is open, so the add-on works in the background.
    pub fn storage(
        &mut self,
        title: &str,
        place: impl Fn(&T) -> Option<Storage> + 'static,
    ) -> More<'_> {
        self.works_in_background();
        self.says.storage = STORAGE;
        self.show(given("storage", &place), Place::Storage, title, move |this, _, _| {
            place(this).map_or(Content::Nothing, |own| Content::Storage(Box::new(own)))
        })
    }

    // Other add-ons.

    /// Adds to a place another add-on opened: `app.region("league-of-legends/match", Self::tips)`.
    /// The method can take what the place is about ([`crate::region`]).
    pub fn region<M>(&mut self, name: &str, view: impl Fills<T, M>) -> More<'_> {
        let region = name.to_owned();
        self.show(named(&view), Place::Region(name.to_owned()), "", move |this, about, handlers| {
            let view = view.view(this, &region, about);
            view.map_or(Content::Nothing, |view| Content::View(view.into_node(handlers)))
        })
    }

    /// Opens a place to others by its short name; [`crate::region::region`] puts it into a view.
    pub fn opens(&mut self, region: &str) {
        self.says.regions.extend(region::full_name(region));
    }

    /// Provides an interface to other add-ons ([`crate::interface`]).
    pub fn provide<I: Provide<T>>(&mut self) {
        self.says.provides.push(I::NAME.to_owned());
        self.served.push((I::NAME, Rc::new(I::serve)));
    }

    /// Cannot work without an interface: without it the app says which add-on is missing.
    pub fn needs<I: crate::interface::Interface>(&mut self) {
        self.says.needs.push(I::NAME.to_owned());
    }

    // Behind the scenes.

    /// Listens to an event; its type says to which: `fn saved(&self, ClipSaved(clip): ClipSaved)`.
    /// A handler that needs nothing of it still names it: `fn closed(&self, _: GameEnded)`.
    pub fn on<E: Event, M>(&mut self, action: impl Action<T, E, M>) {
        let is_told_here = E::TOPIC.starts_with(crate::event::OWN);
        if !is_told_here && !self.says.listens.iter().any(|own| own == E::TOPIC) {
            self.says.listens.push(E::TOPIC.to_owned());
        }
        let heard: Heard<T> = Rc::new(move |this, data| {
            let Some(event) = E::read(data) else {
                crate::run::warn_once(E::TOPIC, "came in a form this add-on cannot read");
                return None;
            };
            action.start(this, event)
        });
        self.heard.push((E::TOPIC, heard));
    }

    /// Colours the user can pick for the whole app, in the settings.
    ///
    /// ```ignore
    /// app.theme(Theme::dark([("frame", "#0a1420"), ("text_primary", "#f0e6d2"), ("accent", "#c8aa6e")]));
    /// ```
    ///
    /// Three colours are enough: the others follow them, and one that would not read is moved until
    /// it does.
    pub fn theme(&mut self, theme: Theme) {
        self.says.theme = Some(theme);
    }

    /// Colours of its own for what is the add-on's alone: its pages, its sheets and its panels
    /// beside the player. The rest of the app stays as it is, and the user can switch it off.
    ///
    /// ```ignore
    /// app.look(Theme::dark([("frame", "#0a1420"), ("text_primary", "#f0e6d2"), ("accent", "#c8aa6e")]));
    /// ```
    pub fn look(&mut self, look: Theme) {
        self.says.look = Some(look);
    }

    /// Goes on working while no window is open and none of its games runs. An add-on that does
    /// not say so rests then.
    pub fn works_in_background(&mut self) {
        self.says.works_in_background = true;
    }

    /// Is on until the user says otherwise, for an add-on that ships with Backspin and brings
    /// something Backspin did before; for any other it says nothing.
    pub fn on_at_first(&mut self) {
        self.says.on_at_first = true;
    }

    /// Asks for a permission, with the reason the user reads. Asked for twice, by the add-on and a
    /// library it uses, it stands there once with the first reason.
    pub fn may(&mut self, permission: Permission, reason: &str) {
        if self.says.permissions.iter().any(|wish| wish.permission == permission) {
            return;
        }
        self.says.permissions.push(Wish { permission, reason: reason.to_owned() });
    }

    /// Asks for the internet: one host, `discord.com`, or `*.example.com`.
    pub fn may_reach(&mut self, host: &str, reason: &str) {
        self.may(Permission::Internet(host.to_owned()), reason);
    }

    /// Asks for the address the user enters into a setting of this add-on, a text or a [`Secret`] by
    /// its field's name: `app.may_reach_entered("webhook", "to switch your lamps")`. Each request
    /// then goes to that scheme, host and port as they stand there now. `http://` works for this PC
    /// and for devices at home. The add-on cannot change that setting itself.
    ///
    /// [`Secret`]: crate::settings::Secret
    pub fn may_reach_entered(&mut self, setting: &str, reason: &str) {
        self.may(Permission::Entered(setting.to_owned()), reason);
    }

    /// Brings a game: what `bsp-integration` knows of it. Backspin's own games are on until the
    /// user says otherwise.
    pub fn brings_game(&mut self, game: String) {
        self.says.games.push(game);
        self.on_at_first();
    }
}

/// What a view says of its place: an empty one leaves the place as if nobody added to it.
fn shown(view: impl IntoView, handlers: &mut Vec<Handler>) -> Content {
    match view.into_view().into_node(handlers) {
        Node { kind: Kind::Nothing, .. } => Content::Nothing,
        node => Content::View(node),
    }
}

impl<T> Added<T> {
    fn new(name: Name, place: Place, title: impl Into<String>) -> Self {
        let has_own_id = name.id.is_some();
        let id = name.id.unwrap_or_else(|| joined(&place, handler_name(&name.handler)));
        let contribution = Contribution::new(id, place, title);
        let method = method_name(&name.handler);
        Self { contribution, has_own_id, method, drawn: None, stands: None, runs: None }
    }
}

/// Where the id of a contribution comes from.
struct Name {
    /// The one the add-on gave; without it one is made from the handler.
    id: Option<String>,
    /// The path of the handler, `discord::Discord::badge`.
    handler: String,
}

/// `clip-menu-send`: one method can stand in several places.
fn joined(place: &Place, handler: &str) -> String {
    let mut id = String::new();
    for letter in name_of(place).chars() {
        if letter.is_ascii_uppercase() && !id.is_empty() {
            id.push('-');
        }
        id.push(letter.to_ascii_lowercase());
    }
    let region = match place {
        Place::Region(name) => name.as_str(),
        _ => "",
    };
    let parts = [region, handler].into_iter().flat_map(|part| part.split(['_', '/', '.']));
    for part in parts.filter(|part| !part.is_empty()) {
        id.push('-');
        id.push_str(&part.to_ascii_lowercase());
    }
    id
}

fn named<F>(_: &F) -> Name {
    Name { id: None, handler: plain_path(std::any::type_name::<F>()) }
}

fn given<F>(id: &str, handler: &F) -> Name {
    Name { id: Some(id.to_owned()), ..named(handler) }
}

/// The path of a handler in its type's name, without the types it works on.
fn plain_path(mut name: &str) -> String {
    // `Self::open.with(id)`: the method is the first of the two types in it.
    while let Some(bound) = name.strip_prefix("backspin::action::Bound<") {
        name = bound;
    }
    let mut depth = 0_u32;
    let mut plain = String::new();
    for letter in name.chars() {
        match letter {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => break,
            _ if depth == 0 => plain.push(letter),
            _ => {}
        }
    }
    plain
}

/// A method's own name in its path: `discord::Discord::badge` as `badge`. A closure has none; one
/// written in `install` is called after that, one written in `setup` stays without.
fn handler_name(path: &str) -> &str {
    let own = path.rsplit("::").find(|part| !part.is_empty() && !part.starts_with('{'));
    own.filter(|own| *own != "setup").unwrap_or_default()
}

/// A method as its author searches it: `glow::Glow::details` as `Glow::details`; empty for a
/// closure.
fn method_name(path: &str) -> String {
    let parts: Vec<&str> = path.split("::").filter(|part| !part.is_empty()).collect();
    match parts.as_slice() {
        [.., last] if last.starts_with('{') => String::new(),
        [.., of, last] => format!("{of}::{last}"),
        _ => parts.concat(),
    }
}

/// The frame an overlay paints, in the size of the picture it lies on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub at: Span,
    pub width: f32,
    pub height: f32,
}

/// The clips of each key, in the order of its first clip.
fn grouped(clips: &[Clip], key: impl Fn(&Clip) -> Option<String>) -> Vec<(String, Vec<&Clip>)> {
    let mut groups: Vec<(String, Vec<&Clip>)> = Vec::new();
    let mut places: BTreeMap<String, usize> = BTreeMap::new();
    for clip in clips {
        let Some(key) = key(clip) else { continue };
        let place = *places.entry(key.clone()).or_insert(groups.len());
        match groups.get_mut(place) {
            Some((_, own)) => own.push(clip),
            None => groups.push((key, vec![clip])),
        }
    }
    groups
}

/// What stands over a group of clips on the wall ([`Setup::wall`]). It has one form for every
/// game, so a wall of several games stays calm. Over a single clip there is no heading: its title
/// and line stand on the card.
///
/// ```ignore
/// Heading::new(&own.champion)
///     .picture(asset(format!("pictures/{}.png", own.champion)))
///     .line(format!("{} · {}", own.queue, own.length))
///     .chip(if own.won { "Victory" } else { "Defeat" }, if own.won { Tone::Good } else { Tone::Bad })
/// ```
#[derive(Default)]
pub struct Heading {
    drawn: backspin_contract::place::Heading,
    single_game_view: Option<View>,
    menu: Vec<Entry>,
    in_one_line: bool,
}

impl Heading {
    pub fn new(title: impl Into<String>) -> Self {
        let mut own = Self::default();
        own.drawn.title = title.into();
        own
    }

    /// Before the title.
    #[must_use]
    pub fn picture(mut self, picture: Picture) -> Self {
        self.drawn.picture = Some(picture);
        self
    }

    /// Quieter words behind the title.
    #[must_use]
    pub fn line(mut self, line: impl Into<String>) -> Self {
        self.drawn.line = line.into();
        self
    }

    /// A short word with a tone.
    #[must_use]
    pub fn chip(mut self, text: impl Into<String>, tone: Tone) -> Self {
        self.drawn.chips.push(Badge { text: text.into(), tone, ..Badge::default() });
        self
    }

    /// A small picture at the end, with its name.
    #[must_use]
    pub fn small_picture(mut self, picture: Picture, name: impl Into<String>) -> Self {
        self.drawn.pictures.push(NamedPicture { picture, name: name.into() });
        self
    }

    /// A small drawing at the end, 96 by 24 points: how a score went, how close a match was.
    /// `Drawing::new(96.0, 24.0).line(points, 2.0, Tone::Accent)`
    #[must_use]
    pub fn drawing(mut self, drawing: Drawing) -> Self {
        self.drawn.drawing = Some(drawing);
        self
    }

    /// A view of your own in place of the whole heading, while only this game is on the wall.
    /// Among other games the title and what stands beside it are shown all the same.
    #[must_use]
    pub fn single_game_view(mut self, view: impl IntoView) -> Self {
        self.single_game_view = Some(view.into_view());
        self
    }

    /// Its menu.
    #[must_use]
    pub fn menu(mut self, entries: impl IntoIterator<Item = Entry>) -> Self {
        self.menu.extend(entries);
        self
    }

    /// Its clips in one line that scrolls sideways.
    #[must_use]
    pub fn clips_in_one_line(mut self) -> Self {
        self.in_one_line = true;
        self
    }

    fn into_group(
        self,
        key: String,
        clips: Vec<ClipId>,
        handlers: &mut Vec<Handler>,
    ) -> backspin_contract::place::Group {
        let mut heading = self.drawn;
        heading.single_game_view =
            self.single_game_view.map(|view| Box::new(view.into_node(handlers)));
        let menu = entries(self.menu, handlers);
        backspin_contract::place::Group { key, clips, heading, in_one_line: self.in_one_line, menu }
    }
}

/// A small mark with an icon: `badge(Icon::STAR).hint("Best of the day")`.
pub fn badge(icon: Icon) -> Badge {
    Badge { icon: Some(icon), ..Badge::default() }
}

/// Something on the timeline ([`Setup::moments`], [`Setup::lane`]).
///
/// ```ignore
/// Mark::on(moment).label("Triple kill").detail(column(kills.iter().map(Self::kill)))
/// ```
pub struct Mark {
    moment: Moment,
    detail: Option<View>,
}

impl Mark {
    /// A moment of its own.
    pub fn new(kind: impl Into<String>, at: Span) -> Self {
        let moment = Moment { kind: kind.into(), at, ..Moment::default() };
        Self { moment, detail: None }
    }

    /// More about a moment the clip has.
    pub fn on(moment: &Moment) -> Self {
        Self { moment: moment.clone(), detail: None }
    }

    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.moment.label = label.into();
        self
    }

    /// How long it goes on.
    #[must_use]
    pub fn lasts(mut self, length: Span) -> Self {
        self.moment.length = length;
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.moment.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn tone(mut self, tone: Tone) -> Self {
        self.moment.tone = tone;
        self
    }

    /// Stands below the preview while the pointer rests on it.
    #[must_use]
    pub fn detail(mut self, view: impl crate::view::IntoView) -> Self {
        self.detail = Some(view.into_view());
        self
    }

    fn into_mark(self, handlers: &mut Vec<Handler>) -> backspin_contract::place::Mark {
        let detail = self.detail.map(|view| view.into_node(handlers));
        backspin_contract::place::Mark { moment: self.moment, detail }
    }
}

/// What an add-on says on a clip's card ([`Setup::card`]):
/// `CardFace::new().title("Ace").badge(badge(Icon::TROPHY))`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardFace(pub(crate) Card);

impl CardFace {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stands in the place of the title when the user gave the clip none.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.0.title = title.into();
        self
    }

    /// The second line.
    #[must_use]
    pub fn line(mut self, line: impl Into<String>) -> Self {
        self.0.line = line.into();
        self
    }

    /// A mark in the picture's corner.
    #[must_use]
    pub fn badge(mut self, badge: Badge) -> Self {
        self.0.badges.push(badge);
        self
    }

    /// A small round picture before the words.
    #[must_use]
    pub fn picture(mut self, picture: Picture) -> Self {
        self.0.picture = Some(picture);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::{Place, handler_name, joined, method_name, plain_path};

    #[test]
    fn an_id_is_made_from_the_place_and_the_method_and_never_from_words() {
        let cases = [
            ("discord::Discord::send_it", "clip-menu-send-it"),
            ("<league::League as backspin::Addon>::setup::{{closure}}", "clip-menu"),
            ("kit::install<league::League, i32>::{{closure}}", "clip-menu-install"),
            ("backspin::action::Bound<a::A::open, alloc::vec::Vec<u8>>", "clip-menu-open"),
            ("<a::A as kit::Card<b::B>>::face", "clip-menu-face"),
        ];
        for (name, id) in cases {
            let path = plain_path(name);
            assert_eq!(joined(&Place::ClipMenu, handler_name(&path)), id, "{name}");
        }
        assert_eq!(
            joined(&Place::Region("league/match".into()), "view"),
            "region-league-match-view"
        );
    }

    #[test]
    fn a_method_is_told_as_it_is_written_and_a_closure_has_none() {
        assert_eq!(method_name(&plain_path("glow::Glow::details")), "Glow::details");
        let bound = "backspin::action::Bound<a::b::A::open, u8>";
        assert_eq!(method_name(&plain_path(bound)), "A::open");
        assert_eq!(method_name(&plain_path("a::A::setup::{{closure}}")), "");
    }
}

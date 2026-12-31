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
//!
//! A page, a page of the settings and a part beside the player can be a component:
//! `app.page("calendar", "Calendar", Calendar::new)`, or a method that returns one where it has
//! inputs. It is the add-on's then: what it remembers is still there when the user comes back, and
//! its `run` goes on only while it is shown. One about a clip is kept for the clip that was open
//! last.

mod areas;
mod faces;
mod more;
mod names;
mod picked;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use backspin_contract::clip::{Clip, Span};
use backspin_contract::drawing::Drawing;
use backspin_contract::layer::{Film, Layer};
use backspin_contract::package::{Matter, Other, Permission, Rule, Theme, Wish};
use backspin_contract::place::{Card, Content, Contribution, Does, Place, Stands, Subject};
use backspin_contract::view::Node;
use backspin_contract::{Blob, package};

use crate::action::{Action, Handler, Listed, Task, work};
use crate::event::Event;
use crate::interface::{Asked, Provide};
use crate::region::Fills;
use crate::run::{self, Calling};
use crate::settings::Settings;
use crate::storage::{STORAGE, Storage};
use crate::view::{Entry, IntoView, View, clip_of, entries};
use faces::grouped;
pub use faces::{CardFace, Frame, Heading, Mark, badge};
pub use more::{AddedPage, IsThere, More};
use names::{Name, given, handler_name, joined, method_name, named};
pub use picked::{OnWall, Picked};

type Drawn<T> = Rc<dyn Fn(&Rc<T>, &Subject, &mut Vec<Handler>) -> Content>;
type When<T> = Rc<dyn Fn(&T, &Subject) -> bool>;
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
    /// Whether it is there now ([`AddedPage::when`], [`More::when`]).
    pub(crate) stands: Option<When<T>>,
    pub(crate) runs: Option<Runs<T>>,
    /// What happens when the user left it ([`More::on_close`]).
    pub(crate) closes: Option<Handler>,
}

/// What an add-on adds. See the module.
pub struct Setup<T> {
    pub(crate) added: Vec<Added<T>>,
    pub(crate) heard: Vec<(&'static str, Heard<T>)>,
    pub(crate) served: Vec<(&'static str, Served<T>)>,
    pub(crate) says: package::Setup,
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

    /// A page with an entry in the navigation: a method that returns its view, or a component,
    /// `Calendar::new`, which remembers what it remembers as long as the add-on runs.
    pub fn page<M>(
        &mut self,
        id: &str,
        title: &str,
        view: impl Fills<T, (), M, Gives: IntoView>,
    ) -> AddedPage<'_, T> {
        let at = self.added.len();
        self.show(given(id, &view), Place::Page, title, move |this, subject, handlers| {
            shown(view.of(this, "", subject), handlers)
        });
        #[expect(clippy::indexing_slicing, reason = "the page added a line above")]
        AddedPage(&mut self.added[at])
    }

    /// Something to do from the command search, and by a key: `.key("Ctrl+M")`.
    pub fn command<M>(&mut self, title: &str, action: impl Action<T, (), M>) -> More<'_> {
        let (name, work) = (named(&action), work(action));
        self.do_it(name, Place::Command, title, move |this, _| work(this, ()))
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
    ///     clip.fact::<Match>().map(|played| played.id)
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

    /// A section of the list on the left of the wall. Its lines put their clips there
    /// ([`View::shows`]).
    pub fn rail<V: IntoView>(&mut self, title: &str, view: impl Fn(&T) -> V + 'static) -> More<'_> {
        let name = named(&view);
        // Of the lines that stand there: whoever shows the clips of one need not draw them all.
        let last: RefCell<BTreeMap<String, Listed>> = RefCell::default();
        self.show(name, Place::Rail, title, move |this, subject, handlers| {
            let Subject::Shown(key) = subject else {
                let (node, lists) = view(this).into_view().into_node_with_lists(handlers);
                last.replace(lists);
                run::redraw_lines();
                return content_of(node);
            };
            let lists = if run::stands_beside() {
                last.borrow().get(key).cloned()
            } else {
                view(this).into_view().into_lists().remove(key)
            };
            lists.map_or(Content::Nothing, |lists| Content::Clips {
                key: key.clone(),
                clips: lists(),
            })
        })
    }

    /// A button above the wall. The handler gets the clips that are shown, or [`OnWall`] with the
    /// user's filter and their number.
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
    pub fn clip_details<M>(
        &mut self,
        title: &str,
        view: impl Fills<T, Clip, M, Gives: IntoView>,
    ) -> More<'_, IsThere<'_, T, Clip>> {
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
        let (name, work) = (named(&action), work(action));
        let more =
            self.do_it(name, place, title, move |this, subject| work(this, A::picked(subject)?));
        more.0.one_clip = A::IS_ONE;
        more
    }

    // The player.

    /// A panel beside the player.
    pub fn player_panel<M>(
        &mut self,
        title: &str,
        view: impl Fills<T, Clip, M, Gives: IntoView>,
    ) -> More<'_, IsThere<'_, T, Clip>> {
        self.about_clip(Place::PlayerPanel, title, view)
    }

    /// A part of the clip's details beside the player, above its moments and its sound. It brings
    /// its own heading; the tools of its root stand in the head of the details.
    pub fn player_details<M>(
        &mut self,
        title: &str,
        view: impl Fills<T, Clip, M, Gives: IntoView>,
    ) -> More<'_, IsThere<'_, T, Clip>> {
        self.about_clip(Place::PlayerDetails, title, view)
    }

    fn about_clip<M>(
        &mut self,
        place: Place,
        title: &str,
        view: impl Fills<T, Clip, M, Gives: IntoView>,
    ) -> More<'_, IsThere<'_, T, Clip>> {
        let mut added = Added::new(named(&view), place, title);
        added.drawn = Some(Rc::new(move |this: &Rc<T>, subject: &Subject, handlers: &mut _| {
            let is_about_one = clip_of(subject).is_some();
            shown(is_about_one.then(|| view.of(this, "", subject)), handlers)
        }));
        More::about(&mut self.added, added)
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
    /// covers the picture. One with [`More::layer`] is the user's to move, to size and to change in
    /// the app's editor.
    pub fn overlay(
        &mut self,
        id: &str,
        title: &str,
        paint: impl Fn(&T, &Clip, &Frame) -> Drawing + 'static,
    ) -> More<'_> {
        self.show(given(id, &paint), Place::Overlay, title, move |this, subject, _| {
            let Subject::Frames { clip, from, step_us, count, drawn } = subject else {
                return Content::Nothing;
            };
            let step = i64::from(*step_us);
            let drawn = Rc::new(drawn.as_ref().clone());
            let [width, height] = drawn.size;
            let frames = (0..i64::from(*count)).map(|at| {
                let at = Span(from.0 + at * step / 1000);
                paint(this, clip, &Frame { at, width, height, drawn: Rc::clone(&drawn) })
            });
            Content::Frames(frames.collect())
        })
    }

    /// Lets the user lay files of their own over a clip: `app.film("picture", "Picture", Film::Picture)`.
    /// It has no method. The app takes the file, shows it in the player and in an export, and keeps with
    /// the clip where it stands, how large it is and when it shows. `title` is what the user adds.
    pub fn film(&mut self, id: &str, title: &str, film: Film) -> More<'_> {
        let name = Name { id: Some(id.to_owned()), handler: String::new() };
        let more = More::of(&mut self.added, Added::new(name, Place::Overlay, title));
        more.layer(Layer { film: Some(film), ..Layer::default() })
    }

    // Settings and the tray.

    /// A page of settings, drawn from a struct with `#[derive(Settings)]`. An add-on with a
    /// [page of its own](Self::settings_page) shows them there itself, and one with an
    /// [overlay](Self::overlay) has them where overlays are edited.
    pub fn settings<S: Settings>(&mut self) {
        self.says.settings.extend(S::fields());
    }

    /// A page of the settings the add-on draws itself.
    pub fn settings_page<M>(
        &mut self,
        title: &str,
        view: impl Fills<T, (), M, Gives: IntoView>,
    ) -> More<'_, IsThere<'_, T, ()>> {
        let mut added = Added::new(named(&view), Place::Settings, title);
        added.drawn = Some(Rc::new(move |this: &Rc<T>, subject: &Subject, handlers: &mut _| {
            shown(view.of(this, "", subject), handlers)
        }));
        More::about(&mut self.added, added)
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

    /// A row of the quick settings: `title`, and at its end the control the method gives.
    pub fn quick<V: IntoView>(
        &mut self,
        title: &str,
        view: impl Fn(&T) -> V + 'static,
    ) -> More<'_> {
        self.view(named(&view), Place::Quick, title, view)
    }

    /// An entry in the recorder's tray menu, there whether a window of Backspin is open or not. What
    /// the add-on tells the user then ([`crate::app::tell`]) comes up at the tray's icon while none is.
    pub fn tray<M>(&mut self, title: &str, action: impl Action<T, (), M>) -> More<'_> {
        let (name, work) = (named(&action), work(action));
        self.do_it(name, Place::Tray, title, move |this, _| work(this, ()))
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

    /// Provides an interface to other add-ons ([`crate::interface`]).
    pub fn provide<I: Provide<T>>(&mut self) {
        self.says.provides.push(I::NAME.to_owned());
        self.served.push((I::NAME, Rc::new(I::serve)));
    }

    /// Cannot work without another add-on, by its id: while that is off, not there or older than
    /// `from`, this one rests, and the user reads why and gets a button for it. `why` goes on after
    /// "it needs League of Legends". `"1.2"` takes 1.2 and every later 1.x, and not 2.0, which may
    /// have dropped what you use.
    ///
    /// ```ignore
    /// app.needs("league-of-legends", "1.2", "to show your notes beside each match");
    /// ```
    pub fn needs(&mut self, addon: &str, from: &str, why: &str) {
        self.says.needs_addons.push(other(addon, from, why));
    }

    /// Does more with another add-on and works without it: [`app::has`](crate::app::has) says whether
    /// it is there. The user reads `why` among the add-on's details, after "Goes well with Collections".
    ///
    /// ```ignore
    /// app.goes_with("organise", "1.0", "to put a match's clips into a collection");
    /// ```
    pub fn goes_with(&mut self, addon: &str, from: &str, why: &str) {
        self.says.goes_with.push(other(addon, from, why));
    }

    /// Cannot work without an interface, whoever provides it: it rests as with [`Self::needs`].
    pub fn needs_interface<I: crate::interface::Interface>(&mut self) {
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
        let work = work(action);
        let heard: Heard<T> = Rc::new(move |this, data| {
            let Some(event) = E::read(data) else {
                crate::run::warn_once(E::TOPIC, "came in a form this add-on cannot read");
                return None;
            };
            work(this, event)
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

    /// Goes on working while no window is open and none of its games runs, as long as Backspin's
    /// recorder does. An add-on that does not say so rests then.
    pub fn works_in_background(&mut self) {
        self.says.works_in_background = true;
    }

    /// Is on until the user says otherwise, for an add-on that ships with Backspin and brings
    /// something Backspin did before; for any other it says nothing.
    pub fn enabled_by_default(&mut self) {
        self.says.enabled_by_default = true;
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

    /// Says in a sentence what this add-on does and does not do about a `matter`, a line on the
    /// Add-ons page: `app.rule(Matter::Network, "Connects only to the server you enter.")`. Without
    /// one the page says what its permissions allow.
    pub fn rule(&mut self, matter: Matter, rule: &str) {
        self.says.rules.push(Rule { about: matter, rule: rule.to_owned() });
    }

    /// Brings a game: what `bsp-integration` knows of it. Backspin's own games are on until the
    /// user says otherwise.
    pub fn brings_game(&mut self, game: String) {
        self.says.games.push(game);
        self.enabled_by_default();
    }
}

fn other(addon: &str, from: &str, why: &str) -> Other {
    let [addon, from, why] = [addon, from, why].map(str::to_owned);
    Other { addon, from, why, name: String::new() }
}

/// What a view says of its place: an empty one leaves the place as if nobody added to it.
fn shown(view: impl IntoView, handlers: &mut Vec<Handler>) -> Content {
    content_of(view.into_place().into_node(handlers))
}

fn content_of(node: Node) -> Content {
    if node.kind.is_nothing() { Content::Nothing } else { Content::View(node) }
}

impl<T> Added<T> {
    fn new(name: Name, place: Place, title: impl Into<String>) -> Self {
        Self::standing(name, (place, Stands::Beside), title)
    }

    fn standing(name: Name, (place, stands): (Place, Stands), title: impl Into<String>) -> Self {
        let has_own_id = name.id.is_some();
        let id = name.id.unwrap_or_else(|| joined(&place, stands, &handler_name(&name.handler)));
        let contribution = Contribution { stands, ..Contribution::new(id, place, title) };
        let method = method_name(&name.handler);
        let (drawn, stands, runs, closes) = (None, None, None, None);
        Self { contribution, has_own_id, method, drawn, stands, runs, closes }
    }
}

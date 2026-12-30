//! What an add-on shows, built from functions. The app draws it with its own widgets.
//!
//! ```ignore
//! column((
//!     row((title("Matches"), spacer(), button("Reload").icon(Icon::ARROW_CLOCKWISE).on_click(Self::reload))),
//!     field(&self.search).placeholder("Champion"),
//!     list(matches.len(), 56.0, |at| self.row(&matches[at])),
//! ))
//! ```
//!
//! - Children are a tuple, an array or a `Vec`; a `&str` or a `String` is a text; an `Option` that
//!   is empty takes no space.
//! - A view is a value: put it in a variable, return it from a method, choose with `if`.
//! - Colours are tones and spaces are names, so every view fits the app and its themes.

mod alive;
mod area;
mod arrange;
mod controls;
pub mod hands;
pub mod kit;
mod live;
mod look;
mod menu;
mod rich;
mod style;
mod when;
mod widgets;

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::panic::Location;

use backspin_contract::clip::{Clip, ClipId};
use backspin_contract::place::Subject;
use backspin_contract::view::{
    Counted, EmptyWall, Icon, Kind, Look, Node, On, Paint, Reaction, Room, Shows,
};

use crate::action::{Action, FromValue, Handler, Listed, Lists, both, erase, listed};
use crate::run;
pub use alive::Alive;
use alive::keep;
pub use area::{Area, Path, path};
pub use arrange::{Arranges, HoldsOthers, Others, Part, Parts, added};
pub use controls::{
    Picked, Placed, Pointing, Ranging, Set, pickable, point, pressable, range, toggleable, walk,
};
pub use hands::{
    Click, Does, DoubleClick, Drag, Hold, Key, PointerOver, Press, Release, SingleClick, Trigger,
    Wheel,
};
pub(crate) use live::Draft;
pub use live::{
    Clock, Flag, Number, Pointer, Position, Read, Reading, clock, each, flag, local, place,
    pointer, scope, value,
};
pub(crate) use menu::entries;
pub use menu::{Entry, entry, separator};
pub use rich::{IntoPiece, Piece, Words, piece};
pub use style::{Fills, Painted, Paints, Roomed, Style, share};
pub use when::{
    Busy, CanDrop, Checked, Condition, Dark, Disabled, Dragged, DropOver, DropRefused, Empty,
    Focus, FocusSeen, FocusWithin, GameRuns, HostGone, Hover, Invalid, LessMotion, Light, Mixed,
    Open, Pressed, ReadOnly, Renaming, Selected, Unsent, While, WindowBehind, anywhere, high, low,
    narrow, wide, within,
};
pub use widgets::{
    Shelf, asset, board, board_part, button, card, check, chip, clips, column, columns, display,
    divider, drawing, empty, field, figure, figures, finder, flash, grid, heading, hour, icon,
    item, keyed_list, label, lead, letters, level, link, list, menu, message, meter, number,
    opener, options, phrase, pick_action, pick_choice, pick_row, picker, picture, player, progress,
    qr, rate, row, scroll, secret_field, section, segments, select, sentence, setting, shelf,
    shown_count, sign, skeleton, slider, small, spacer, split, stack, stat, switch, table, tabs,
    text, text_field, tick, title, toggle, tokens, wrap,
};

/// A piece of a view. `V` is what its `on_change` brings: the text of a field, the state of a
/// toggle; nothing for most.
pub struct View<V = ()> {
    /// Apart from it: this is 600 bytes, and a view that is put into another is handed on a few
    /// times. An add-on's stack would be full of them where views stand deep in each other.
    inside: Box<Inside>,
    value: PhantomData<V>,
}

/// What a [`View`] is made of.
#[doc(hidden)]
#[derive(Clone)]
pub struct Inside {
    kind: Kind,
    look: Look,
    children: Vec<View>,
    key: String,
    on: Vec<(On, Handler)>,
    menu: Vec<Entry>,
    tools: Vec<View>,
    /// What the numbers of actions in `look` and `kind` stand for until the tree is put together:
    /// the place in this list.
    handlers: Vec<Handler>,
    /// Which clips [`Look::shows`] puts on the wall.
    lists: Option<Listed>,
    /// What says how others in it stand to each other ([`arrange`]).
    arranges: Option<arrange::Arranging>,
    made: &'static Location<'static>,
}

impl<V> Deref for View<V> {
    type Target = Inside;

    fn deref(&self) -> &Inside {
        &self.inside
    }
}

impl<V> DerefMut for View<V> {
    fn deref_mut(&mut self) -> &mut Inside {
        &mut self.inside
    }
}

impl<V> Clone for View<V> {
    fn clone(&self) -> Self {
        Self { inside: self.inside.clone(), value: PhantomData }
    }
}

impl Default for View {
    fn default() -> Self {
        View::of(Kind::Nothing)
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "how it looks stands in a file of its own")]
impl<V> View<V> {
    #[track_caller]
    pub(crate) fn of(kind: Kind) -> Self {
        let inside = Inside {
            kind,
            look: Look::default(),
            children: Vec::new(),
            key: String::new(),
            on: Vec::new(),
            menu: Vec::new(),
            tools: Vec::new(),
            handlers: Vec::new(),
            lists: None,
            arranges: None,
            made: Location::caller(),
        };
        Self { inside: Box::new(inside), value: PhantomData }
    }

    /// One of this kind around `children`.
    #[track_caller]
    pub(crate) fn around(kind: Kind, children: Vec<View>) -> Self {
        let mut own = Self::of(kind);
        own.children = children;
        own
    }

    /// Keeps a handler for something in its kind or its look; the number that stands for it there.
    pub(crate) fn keep(&mut self, handler: Handler) -> u32 {
        keep(&mut self.handlers, handler)
    }

    /// Says to the developer that a word does nothing on what this is.
    #[track_caller]
    fn misused(&self, word: &str, fits: &str) {
        run::misused(word, &self.kind, fits, Location::caller());
    }

    /// Puts more into it.
    pub(crate) fn add(&mut self, children: impl Children) {
        self.children.extend(children.into_views());
    }

    pub(crate) fn kind_mut(&mut self) -> &mut Kind {
        &mut self.kind
    }

    fn change<W>(self) -> View<W> {
        View { inside: self.inside, value: PhantomData }
    }

    /// The tree as the app gets it, its handlers put into the list.
    pub(crate) fn into_node(self, handlers: &mut Vec<Handler>) -> Node {
        let mut inside = self.inside;
        if let (Some(shows), Some(lists)) = (&mut inside.look.shows, &inside.lists) {
            shows.clips = lists();
        }
        let Inside { kind, look, children, key, on, menu, tools, handlers: kept, made, .. } =
            *inside;
        let mut own = Node { kind, look: Box::new(look), key, ..Node::default() };
        if !kept.is_empty() {
            let first = u32::try_from(handlers.len()).unwrap_or(u32::MAX);
            handlers.extend(kept);
            own.each_action(&mut |action| *action += first);
        }
        own.look.menu = entries(menu, handlers);
        if let Kind::Menu { entries: all, .. } = &mut own.kind {
            *all = std::mem::take(&mut own.look.menu);
        }
        let on = on.into_iter();
        own.on = on.map(|(on, one)| Reaction { on, action: keep(handlers, one) }).collect();
        own.children = children.into_iter().map(|child| child.into_node(handlers)).collect();
        own.tools = tools.into_iter().map(|tool| tool.into_node(handlers)).collect();
        if cfg!(debug_assertions) {
            own.source = format!("{}:{}", made.file(), made.line());
        }
        own
    }

    /// Keeps its state (what is typed, how far it is scrolled) when its neighbours change.
    #[must_use]
    pub fn key(mut self, key: impl ToString) -> Self {
        self.key = key.to_string();
        self
    }

    /// What a click does.
    #[must_use]
    pub fn on_click<T: 'static, M: 'static>(self, action: impl Action<T, (), M>) -> Self {
        alive::with(self, (On::Click, Click), action)
    }

    /// What happens when the user comes to it: `true` once it is on the screen, `false` when the
    /// pointer is back in the window, as after a look at the browser.
    #[must_use]
    pub fn on_arrive<T: 'static, M: 'static>(self, action: impl Action<T, bool, M>) -> Self {
        self.handled(On::Arrive, erase(action))
    }

    /// What the `×` does that stands on a chip then; for [`tokens`] the handler gets the word.
    #[must_use]
    pub fn on_remove<T: 'static, A: FromValue, M: 'static>(
        self,
        action: impl Action<T, A, M>,
    ) -> Self {
        self.handled(On::Remove, erase(action))
    }

    /// Puts the clips on the wall that a method of yours says, `Self::best`, when it is clicked.
    /// `key` is your own name for them. In the rail the method is asked once the user comes to the
    /// line and again when what it read changes, so a line costs its count ([`View::trailing`]) and
    /// not its clips. [`crate::Setup::shown_head`] says what stands above them.
    ///
    /// ```ignore
    /// item(&own.name, ()).trailing(count).shows(own.id, &own.name, Self::clips_in.with(own.id))
    ///
    /// fn clips_in(&self, id: Id) -> Vec<ClipId> { .. }
    /// ```
    #[must_use]
    pub fn shows<T: 'static, M: 'static>(
        self,
        key: impl ToString,
        title: impl Into<String>,
        clips: impl Lists<T, M>,
    ) -> Self {
        let (key, title) = (key.to_string(), title.into());
        self.showing(Shows { title, key, ..Shows::default() }, clips)
    }

    /// [`View::shows`] with the words your handlers open too: `app::open(Target::Wall(shows))`.
    #[must_use]
    pub fn showing<T: 'static, M: 'static>(
        mut self,
        shows: Shows,
        clips: impl Lists<T, M>,
    ) -> Self {
        self.look.shows = Some(shows);
        self.lists = Some(listed(clips));
        self
    }

    /// Takes what says the clips of its lines out of it, by their key: they are asked for one by
    /// one.
    pub(crate) fn take_lists(&mut self, into: &mut BTreeMap<String, Listed>) {
        let Inside { look, lists, children, tools, .. } = &mut *self.inside;
        if let Some(shows) = look.shows.as_ref().filter(|shows| !shows.key.is_empty())
            && let Some(lists) = lists.take()
        {
            into.entry(shows.key.clone()).or_insert(lists);
        }
        children.iter_mut().chain(tools).for_each(|own| own.take_lists(into));
    }

    /// What stands on the wall while [`View::shows`] has no clip: a title, how clips get there, and
    /// the button that leads back to all clips.
    #[must_use]
    pub fn when_empty(
        mut self,
        (icon, title): (Icon, impl Into<String>),
        text: impl Into<String>,
        way: impl Into<String>,
    ) -> Self {
        if let Some(shows) = &mut self.look.shows {
            let (title, text, way) = (title.into(), text.into(), way.into());
            shows.empty = Some(Box::new(EmptyWall { icon: Some(icon), title, text, way }));
        }
        self
    }

    /// Makes it a clip of the app, whatever you draw: a click opens the clip, and in the library a
    /// right click brings the clip's menu, with what add-ons have there. The clip's keys work on it,
    /// Ctrl and Shift select it with the others, and it is dragged onto a collection or out of the
    /// window. It is lit while the clip is selected; ask for `Selected` in a
    /// [`View::when`] to show that your own way.
    ///
    /// ```ignore
    /// list(wall.count, 32.0, move |at| wall.clip(at).map(|clip| line(&clip).clip(clip.id)))
    /// ```
    #[must_use]
    pub fn clip(mut self, clip: ClipId) -> Self {
        self.look.clip = Some(clip);
        self
    }

    /// Lets the user type over its label, with F2 or a double click; the handler gets the new
    /// one.
    #[must_use]
    pub fn renamed<T: 'static, M: 'static>(self, action: impl Action<T, String, M>) -> Self {
        self.handled(On::Rename, erase(action))
    }

    /// Asks for its name right now: the label is a field with the keyboard in it for as long as
    /// this says so. The handler of [`View::renamed`] ends that; it also hears the label as it
    /// was when the user gives up, and leaves the field open when it refuses the name.
    ///
    /// ```ignore
    /// item(&own.name, ()).renamed(Self::rename.with(own.id)).renaming(self.naming.get() == Some(own.id))
    ///
    /// fn rename(&self, id: Id, name: String) -> Result {
    ///     self.change(|all| all.rename(id, &name))?;
    ///     self.naming.set(None);
    ///     Ok(())
    /// }
    /// ```
    #[must_use]
    pub fn renaming(mut self, is_renaming: bool) -> Self {
        self.look.is_renaming = is_renaming;
        self
    }

    /// Buttons at the end of an [`item`] while the pointer is over it; at the end of the heading
    /// of a [`section`] and of a rail section, always.
    #[must_use]
    pub fn tools(mut self, tools: impl Children) -> Self {
        self.tools.extend(tools.into_views());
        self
    }

    /// At the end of an [`item`]: a count.
    #[must_use]
    #[track_caller]
    pub fn trailing(mut self, words: impl ToString) -> Self {
        if let Kind::Item { trailing, .. } = &mut self.kind {
            *trailing = words.to_string();
        } else {
            self.misused("trailing", "`item(..)`");
        }
        self
    }

    /// The lines of an [`item`] are folded until the user opens it.
    #[must_use]
    #[track_caller]
    pub fn closed(mut self) -> Self {
        if let Kind::Item { starts_closed, .. } = &mut self.kind {
            *starts_closed = true;
        } else {
            self.misused("closed", "`item(..)`");
        }
        self
    }

    /// Its menu on a right click.
    #[must_use]
    pub fn menu(mut self, entries: impl IntoIterator<Item = Entry>) -> Self {
        self.menu.extend(entries);
        self
    }

    /// One view has one handler for each thing a user does; a second one runs after the first.
    fn handled(mut self, on: On, handler: Handler) -> Self {
        self.answers(on, handler);
        self
    }
}

impl<V> Painted for View<V> {
    fn paint_mut(&mut self) -> &mut Paint {
        self.look.paint.get_or_insert_default()
    }
}

impl<V> Roomed for View<V> {
    fn room_mut(&mut self) -> &mut Room {
        self.look.room.get_or_insert_default()
    }
}

impl<V> Alive for View<V> {
    fn parts(&mut self) -> alive::Parts<'_> {
        let Inside { look, handlers, .. } = &mut *self.inside;
        alive::Parts { look, handlers }
    }

    fn answers(&mut self, on: On, handler: Handler) {
        match self.on.iter_mut().find(|(own, _)| *own == on) {
            Some((_, own)) => *own = both(own.clone(), handler),
            None => self.on.push((on, handler)),
        }
    }
}

/// `says` for one and for any larger amount, whose number the app puts in.
pub(crate) fn counted(says: impl Fn(usize) -> String) -> Counted {
    /// No message has it by itself.
    const NUMBER: usize = 90_817_263;
    const COUNT: &str = "{count}";
    let written = crate::words::integer(NUMBER.try_into().unwrap_or_default());
    let many = says(NUMBER).replace(&written, COUNT).replace(&NUMBER.to_string(), COUNT);
    Counted { one: says(1), many }
}

/// What can stand as children: a tuple, an array, a `Vec`, `.iter().map(..)`, an `Option`, one view.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot stand in a view",
    label = "neither a view nor several of them",
    note = "a tuple, an array, a `Vec` and `.map(..)` of views can, and one view by itself: a text, a number, a component, which `#[component]` over a struct makes"
)]
pub trait Children {
    fn into_views(self) -> Vec<View>;
}

/// Anything that is one view: a [`View`], a component, a text, a number, or an `Option` of one.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot stand in a view",
    label = "neither a view nor a component",
    note = "a view, a text, a number, an `Option` of one of them, and a component can: `#[component]` over a struct makes it one"
)]
pub trait IntoView {
    fn into_view(self) -> View;

    /// The same as all that a place of the add-on shows: a component is the add-on's then.
    #[doc(hidden)]
    fn into_place(self) -> View
    where
        Self: Sized,
    {
        self.into_view()
    }
}

impl<V> IntoView for View<V> {
    fn into_view(self) -> View {
        self.change()
    }
}

impl IntoView for &View {
    fn into_view(self) -> View {
        self.clone()
    }
}

impl IntoView for &str {
    #[track_caller]
    fn into_view(self) -> View {
        text(self)
    }
}

impl IntoView for String {
    #[track_caller]
    fn into_view(self) -> View {
        text(self)
    }
}

macro_rules! numbers {
    ($($own:ty)*) => {$(
        impl IntoView for $own {
            #[track_caller]
            fn into_view(self) -> View {
                text(self)
            }
        }
    )*};
}

numbers!(u8 u16 u32 u64 usize i16 i32 i64);

impl<I: IntoView> IntoView for Option<I> {
    fn into_view(self) -> View {
        self.map(IntoView::into_view).unwrap_or_default()
    }

    fn into_place(self) -> View {
        self.map(IntoView::into_place).unwrap_or_default()
    }
}

impl<I: IntoView> Children for I {
    fn into_views(self) -> Vec<View> {
        vec![self.into_view()]
    }
}

/// Nothing: a line without lines below it, `item("Aces", ())`.
impl Children for () {
    fn into_views(self) -> Vec<View> {
        Vec::new()
    }
}

impl<I: IntoView, const N: usize> Children for [I; N] {
    fn into_views(self) -> Vec<View> {
        self.into_iter().map(IntoView::into_view).collect()
    }
}

/// As many as there are of something: `column(parts.iter().map(|part| part.view()))`.
impl<I: Iterator, V: IntoView, F: FnMut(I::Item) -> V> Children for std::iter::Map<I, F> {
    fn into_views(self) -> Vec<View> {
        self.map(IntoView::into_view).collect()
    }
}

/// The children of a component, in its own view: `column(&self.children)`.
impl Children for &Vec<View> {
    fn into_views(self) -> Vec<View> {
        self.clone()
    }
}

impl<I: IntoView> Children for Vec<I> {
    fn into_views(self) -> Vec<View> {
        self.into_iter().map(IntoView::into_view).collect()
    }
}

macro_rules! tuples {
    ($($name:ident)+) => {
        impl<$($name: Children),+> Children for ($($name,)+) {
            fn into_views(self) -> Vec<View> {
                #[expect(non_snake_case, reason = "each is named after its type")]
                let ($($name,)+) = self;
                let mut views = Vec::new();
                $(views.extend($name.into_views());)+
                views
            }
        }
    };
}

tuples!(A);

tuples!(A B);

tuples!(A B C);

tuples!(A B C D);

tuples!(A B C D E);

tuples!(A B C D E F);

tuples!(A B C D E F G);

tuples!(A B C D E F G H);

tuples!(A B C D E F G H I);

tuples!(A B C D E F G H I J);

tuples!(A B C D E F G H I J K);

tuples!(A B C D E F G H I J K L);

/// The clip a place is about.
pub(crate) fn clip_of(subject: &Subject) -> Option<&Clip> {
    match subject {
        Subject::Clip(clip) => Some(clip),
        Subject::Clips(clips) => clips.first(),
        _ => None,
    }
}

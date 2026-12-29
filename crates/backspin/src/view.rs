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

use std::marker::PhantomData;
use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId};
use backspin_contract::drawing::Drawing;
use backspin_contract::place::Subject;
use backspin_contract::view::{
    Align, BoardPart, Choice, Drop as Dropped, Icon, Kind, Look, MenuEntry, Node, On, PickRow,
    Picture, Reaction, Shows, Sizing, Space, Takes, TextStyle, Tone, Value, Weight,
};

use crate::action::{Action, Carried, FromValue, Handler, Moved, both, erase, erase_drop};
use crate::run;
use crate::state::Bind;

/// A piece of a view. `V` is what its `on_change` brings: the text of a field, the state of a
/// toggle; nothing for most.
pub struct View<V = ()> {
    kind: Kind,
    look: Look,
    children: Vec<View>,
    key: String,
    on: Vec<(On, Handler)>,
    menu: Vec<Entry>,
    tools: Vec<View>,
    value: PhantomData<V>,
}

impl Default for View {
    fn default() -> Self {
        View::of(Kind::Nothing)
    }
}

impl<V> View<V> {
    pub(crate) fn of(kind: Kind) -> Self {
        Self {
            kind,
            look: Look::default(),
            children: Vec::new(),
            key: String::new(),
            on: Vec::new(),
            menu: Vec::new(),
            tools: Vec::new(),
            value: PhantomData,
        }
    }

    pub(crate) fn kind_mut(&mut self) -> &mut Kind {
        &mut self.kind
    }

    fn change<W>(self) -> View<W> {
        View {
            kind: self.kind,
            look: self.look,
            children: self.children,
            key: self.key,
            on: self.on,
            menu: self.menu,
            tools: self.tools,
            value: PhantomData,
        }
    }

    /// The tree as the app gets it, its handlers put into the list.
    pub(crate) fn into_node(self, handlers: &mut Vec<Handler>) -> Node {
        let mut look = self.look;
        look.menu = entries(self.menu, handlers);
        let mut kind = self.kind;
        if let Kind::Menu { entries: own, .. } = &mut kind {
            *own = std::mem::take(&mut look.menu);
        }
        let on = self
            .on
            .into_iter()
            .map(|(on, handler)| Reaction { on, action: keep(handlers, handler) })
            .collect();
        let children = self.children.into_iter().map(|child| child.into_node(handlers)).collect();
        let tools = self.tools.into_iter().map(|tool| tool.into_node(handlers)).collect();
        Node { kind, look, children, tools, key: self.key, on }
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
        self.handled(On::Click, erase(action))
    }

    /// What a double click does.
    #[must_use]
    pub fn on_open<T: 'static, M: 'static>(self, action: impl Action<T, (), M>) -> Self {
        self.handled(On::Open, erase(action))
    }

    /// Takes clips that are dropped on it; `says` stands under the pointer: `Add to Aces`.
    #[must_use]
    pub fn takes_clips<T: 'static, M: 'static>(
        mut self,
        says: impl Into<String>,
        action: impl Action<T, Vec<ClipId>, M>,
    ) -> Self {
        self.takes().clips = says.into();
        let read =
            |own: Dropped| (own.from.is_none() && !own.clips.is_empty()).then_some(own.clips);
        self.handled(On::Drop, erase_drop(read, action))
    }

    /// Takes clips the user moves here with Shift, out of what the wall shows ([`View::shows`]):
    /// `Move to Aces`.
    #[must_use]
    pub fn moves_clips<T: 'static, M: 'static>(
        mut self,
        says: impl Into<String>,
        action: impl Action<T, Moved, M>,
    ) -> Self {
        self.takes().moves = says.into();
        let read = |own: Dropped| own.from.map(|from| Moved { clips: own.clips, from });
        self.handled(On::Drop, erase_drop(read, action))
    }

    /// Takes what other views of this add-on carry ([`View::drags`]): `Move into Aces`.
    #[must_use]
    pub fn takes_items<T: 'static, M: 'static>(
        mut self,
        says: impl Into<String>,
        action: impl Action<T, Carried, M>,
    ) -> Self {
        self.takes().items = says.into();
        let read = |own: Dropped| own.item.map(|item| Carried { item, spot: own.spot });
        self.handled(On::Drop, erase_drop(read, action))
    }

    /// Items can go before and after it too, for lines the user puts in order: `Move here`.
    #[must_use]
    pub fn takes_beside(mut self, says: impl Into<String>) -> Self {
        self.takes().beside = says.into();
        self
    }

    /// The items that cannot be dropped here, and why.
    #[must_use]
    pub fn refuses(
        mut self,
        items: impl IntoIterator<Item = impl ToString>,
        because: impl Into<String>,
    ) -> Self {
        let takes = self.takes();
        takes.refuses.extend(items.into_iter().map(|item| item.to_string()));
        takes.because = because.into();
        self
    }

    fn takes(&mut self) -> &mut Takes {
        self.look.takes.get_or_insert_default()
    }

    /// Puts these clips on the wall when it is clicked, at once and without asking the add-on.
    /// `key` is your own name for them: the wall follows when the clips of this key change, and
    /// [`crate::Setup::shown_head`] says what stands above them.
    #[must_use]
    pub fn shows(
        mut self,
        key: impl ToString,
        title: impl Into<String>,
        clips: impl IntoIterator<Item = ClipId>,
    ) -> Self {
        let (key, title, clips) = (key.to_string(), title.into(), clips.into_iter().collect());
        self.look.shows = Some(Shows { title, clips, key });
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
    pub fn trailing(mut self, own: impl ToString) -> Self {
        if let Kind::Item { trailing, .. } = &mut self.kind {
            *trailing = own.to_string();
        }
        self
    }

    /// The lines of an [`item`] are folded until the user opens it.
    #[must_use]
    pub fn closed(mut self) -> Self {
        if let Kind::Item { starts_closed, .. } = &mut self.kind {
            *starts_closed = true;
        }
        self
    }

    /// Lets it be dragged; a drop gets `item` as [`Dropped::Item`].
    #[must_use]
    pub fn drags(mut self, item: impl ToString) -> Self {
        self.look.drags = Some(item.to_string());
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
        match self.on.iter_mut().find(|(own, _)| *own == on) {
            Some((_, own)) => *own = both(own.clone(), handler),
            None => self.on.push((on, handler)),
        }
        self
    }

    /// Between its children.
    #[must_use]
    pub fn gap(mut self, gap: Space) -> Self {
        self.look.gap = Some(gap);
        self
    }

    /// Around its children.
    #[must_use]
    pub fn pad(mut self, pad: Space) -> Self {
        self.look.pad = Some(pad);
        self
    }

    /// Where its children stand across the direction they run in.
    #[must_use]
    pub fn align(mut self, align: Align) -> Self {
        self.look.align = align;
        self
    }

    /// Takes the space left over.
    #[must_use]
    pub fn grow(mut self) -> Self {
        self.look.grow = 1.0;
        self
    }

    /// In points.
    #[must_use]
    pub fn width(mut self, width: f32) -> Self {
        self.look.width = Some(width);
        self
    }

    /// In points.
    #[must_use]
    pub fn height(mut self, height: f32) -> Self {
        self.look.height = Some(height);
        self
    }

    /// No wider than this, in points.
    #[must_use]
    pub fn max_width(mut self, width: f32) -> Self {
        self.look.max_width = Some(width);
        self
    }

    /// A square of this side, for a picture or an icon.
    #[must_use]
    pub fn size(self, side: f32) -> Self {
        self.width(side).height(side)
    }

    /// What its colour says: `.tone(Tone::Good)`.
    #[must_use]
    pub fn tone(mut self, tone: Tone) -> Self {
        self.look.tone = tone;
        self
    }

    /// Bolder.
    #[must_use]
    pub fn strong(mut self) -> Self {
        self.look.is_strong = true;
        self
    }

    /// One step back, for words that matter less.
    #[must_use]
    pub fn muted(mut self) -> Self {
        self.look.is_muted = true;
        self
    }

    /// Digits of one width, for numbers that stand below each other.
    #[must_use]
    pub fn number(mut self) -> Self {
        self.look.is_number = true;
        self
    }

    /// A picture as a circle.
    #[must_use]
    pub fn round(mut self) -> Self {
        self.look.is_round = true;
        self
    }

    /// One line, cut with an ellipsis when it is too long.
    #[must_use]
    pub fn one_line(mut self) -> Self {
        self.look.is_one_line = true;
        self
    }

    /// Looks picked, for a row or a card among others.
    #[must_use]
    pub fn selected(mut self, is_selected: bool) -> Self {
        self.look.is_selected = is_selected;
        self
    }

    /// Cannot be used, and says why.
    #[must_use]
    pub fn disabled(mut self, because: impl Into<String>) -> Self {
        self.look.disabled_because = Some(because.into());
        self
    }

    /// Its tooltip; what a screen reader says of an icon or a picture.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.look.hint = hint.into();
        self
    }

    /// The icon of a button, a chip, a menu, an item or a field.
    #[must_use]
    pub fn icon(mut self, own: Icon) -> Self {
        if let Kind::Button { icon, .. }
        | Kind::Chip { icon, .. }
        | Kind::Menu { icon, .. }
        | Kind::Item { icon, .. }
        | Kind::Field { icon, .. } = &mut self.kind
        {
            *icon = Some(own);
        }
        self
    }

    /// The one button that matters here.
    #[must_use]
    pub fn primary(self) -> Self {
        self.weight(Weight::Primary)
    }

    /// A button without a surface until the pointer is over it.
    #[must_use]
    pub fn quiet(self) -> Self {
        self.weight(Weight::Quiet)
    }

    /// A button that takes something away for good.
    #[must_use]
    pub fn danger(self) -> Self {
        self.weight(Weight::Danger)
    }

    fn weight(mut self, own: Weight) -> Self {
        if let Kind::Button { weight, .. } = &mut self.kind {
            *weight = own;
        }
        self
    }

    /// A button that is at work.
    #[must_use]
    pub fn busy(mut self, own: bool) -> Self {
        if let Kind::Button { is_busy, .. } = &mut self.kind {
            *is_busy = own;
        }
        self
    }

    /// Clips in one line that scrolls sideways.
    #[must_use]
    pub fn in_one_line(mut self) -> Self {
        if let Kind::Clips { in_one_line, .. } = &mut self.kind {
            *in_one_line = true;
        }
        self
    }
}

impl<V: FromValue> View<V> {
    /// What a change does: the handler gets the new value.
    #[must_use]
    pub fn on_change<T: 'static, M: 'static>(self, action: impl Action<T, V, M>) -> Self {
        self.handled(On::Change, erase(action))
    }

    /// Follows a value and changes it, both ways.
    fn follows(self, value: &impl Bind<V>) -> Self {
        let value = value.clone();
        let handler: Handler = std::rc::Rc::new(move |_, sent| {
            if let Some(sent) = V::from_value(sent) {
                value.put(sent);
            }
            None
        });
        self.handled(On::Change, handler)
    }
}

impl View<String> {
    /// What stands in it while it is empty.
    #[must_use]
    pub fn placeholder(mut self, own: impl Into<String>) -> Self {
        if let Kind::Field { placeholder, .. } = &mut self.kind {
            *placeholder = own.into();
        }
        self
    }

    /// What Enter does: the handler gets the text.
    #[must_use]
    pub fn on_submit<T: 'static, M: 'static>(self, action: impl Action<T, String, M>) -> Self {
        self.handled(On::Submit, erase(action))
    }

    /// Offered while the user types.
    #[must_use]
    pub fn suggests(mut self, own: impl IntoIterator<Item = impl Into<String>>) -> Self {
        if let Kind::Field { suggestions, .. } = &mut self.kind {
            suggestions.extend(own.into_iter().map(Into::into));
        }
        self
    }

    /// A text area of this many lines.
    #[must_use]
    pub fn lines(mut self, own: u16) -> Self {
        if let Kind::Field { lines, .. } = &mut self.kind {
            *lines = own;
        }
        self
    }

    /// Takes the keyboard when it appears.
    #[must_use]
    pub fn focused(mut self) -> Self {
        if let Kind::Field { takes_focus, .. } = &mut self.kind {
            *takes_focus = true;
        }
        self
    }
}

/// A row of a picker that was switched: its key, and whether it is on now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub key: String,
    pub is_on: bool,
}

impl FromValue for Picked {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Picked { key, is_on } => Some(Self { key, is_on }),
            _ => None,
        }
    }
}

impl View<Picked> {
    /// What switching a row does.
    #[must_use]
    pub fn on_pick<T: 'static, M: 'static>(self, action: impl Action<T, Picked, M>) -> Self {
        self.handled(On::Pick, erase(action))
    }

    /// What typing a name no row has does, and what the offer is called: `Create`.
    #[must_use]
    pub fn on_create<T: 'static, M: 'static>(
        mut self,
        offer: impl Into<String>,
        action: impl Action<T, String, M>,
    ) -> Self {
        if let Kind::Picker { create, .. } = &mut self.kind {
            *create = Some(offer.into());
        }
        self.handled(On::Create, erase(action))
    }
}

/// Where the user left a part of a board: its key, its corner and its size in the board's units.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub key: String,
    pub at: [f32; 2],
    pub size: [f32; 2],
}

impl FromValue for Placed {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Placed { key, at, size } => Some(Self { key, at, size }),
            _ => None,
        }
    }
}

impl View<Placed> {
    /// Parts land on multiples of it.
    #[must_use]
    pub fn step(mut self, own: f32) -> Self {
        if let Kind::Board { step, .. } = &mut self.kind {
            *step = own;
        }
        self
    }

    /// The part that has its handles, by its key.
    #[must_use]
    pub fn picked(mut self, key: impl Into<String>) -> Self {
        if let Kind::Board { picked, .. } = &mut self.kind {
            *picked = key.into();
        }
        self
    }

    /// A part may be dropped on another one.
    #[must_use]
    pub fn overlapping(mut self) -> Self {
        if let Kind::Board { may_overlap, .. } = &mut self.kind {
            *may_overlap = true;
        }
        self
    }

    /// What the end of a drag does. Keep the place and show the part there.
    #[must_use]
    pub fn on_place<T: 'static, M: 'static>(self, action: impl Action<T, Placed, M>) -> Self {
        self.handled(On::Change, erase(action))
    }

    /// What a click on a part does: show it as the picked one.
    #[must_use]
    pub fn on_pick<T: 'static, M: 'static>(self, action: impl Action<T, Picked, M>) -> Self {
        self.handled(On::Pick, erase(action))
    }
}

impl View<f64> {
    /// How far an arrow or a key goes.
    #[must_use]
    pub fn step(mut self, own: f64) -> Self {
        if let Kind::Number { step, .. } | Kind::Slider { step, .. } = &mut self.kind {
            *step = own;
        }
        self
    }

    /// What stands behind the number: `s`, `%`.
    #[must_use]
    pub fn unit(mut self, own: impl Into<String>) -> Self {
        if let Kind::Number { unit, .. } | Kind::Slider { unit, .. } = &mut self.kind {
            *unit = own.into();
        }
        self
    }
}

fn keep(handlers: &mut Vec<Handler>, handler: Handler) -> u32 {
    handlers.push(handler);
    u32::try_from(handlers.len() - 1).unwrap_or(u32::MAX)
}

/// An entry of a menu.
#[derive(Default)]
pub struct Entry {
    own: MenuEntry,
    handler: Option<Handler>,
    entries: Vec<Entry>,
}

/// An entry of a menu: `entry("Rename", Self::rename.with(id))`.
pub fn entry<T: 'static, M: 'static>(
    label: impl Into<String>,
    action: impl Action<T, (), M>,
) -> Entry {
    let own = MenuEntry { label: label.into(), ..MenuEntry::default() };
    Entry { own, handler: Some(erase(action)), entries: Vec::new() }
}

/// An entry that opens more of them.
pub fn submenu(label: impl Into<String>, entries: impl IntoIterator<Item = Entry>) -> Entry {
    let own = MenuEntry { label: label.into(), ..MenuEntry::default() };
    Entry { own, handler: None, entries: entries.into_iter().collect() }
}

/// A line between two groups of a menu's entries.
pub fn separator() -> Entry {
    Entry::default()
}

impl Entry {
    /// One of the app's icons.
    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.own.icon = Some(icon);
        self
    }

    /// With a check mark.
    #[must_use]
    pub fn checked(mut self, is_checked: bool) -> Self {
        self.own.is_checked = is_checked;
        self
    }

    /// Drawn as something that cannot be taken back.
    #[must_use]
    pub fn danger(mut self) -> Self {
        self.own.is_danger = true;
        self
    }

    /// Cannot be picked, and says why.
    #[must_use]
    pub fn disabled(mut self, because: impl Into<String>) -> Self {
        self.own.disabled_because = Some(because.into());
        self
    }

    /// Its key, `Del` or `Ctrl+Shift+N`, while what has the menu has the focus.
    #[must_use]
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.own.key = key.into();
        self
    }
}

pub(crate) fn entries(own: Vec<Entry>, handlers: &mut Vec<Handler>) -> Vec<MenuEntry> {
    let convert = |entry: Entry| MenuEntry {
        action: entry.handler.map(|handler| keep(handlers, handler)),
        entries: entries(entry.entries, handlers),
        ..entry.own
    };
    own.into_iter().map(convert).collect()
}

/// What can stand as children: a tuple, an array, a `Vec`, an `Option`, one view.
pub trait Children {
    fn into_views(self) -> Vec<View>;
}

/// Anything that is one view: a [`View`], a text, or an `Option` of one.
pub trait IntoView {
    fn into_view(self) -> View;
}

impl<V> IntoView for View<V> {
    fn into_view(self) -> View {
        self.change()
    }
}

impl IntoView for &str {
    fn into_view(self) -> View {
        text(self)
    }
}

impl IntoView for String {
    fn into_view(self) -> View {
        text(self)
    }
}

impl<I: IntoView> IntoView for Option<I> {
    fn into_view(self) -> View {
        self.map(IntoView::into_view).unwrap_or_default()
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

fn parent(kind: Kind, children: impl Children) -> View {
    View { children: children.into_views(), ..View::of(kind) }
}

/// Side by side.
pub fn row(children: impl Children) -> View {
    parent(Kind::Row, children)
}

/// Below each other.
pub fn column(children: impl Children) -> View {
    parent(Kind::Column, children)
}

/// Side by side, going on in the next line.
pub fn wrap(children: impl Children) -> View {
    parent(Kind::Wrap, children)
}

/// In so many columns, line after line.
pub fn grid(columns: u16, children: impl Children) -> View {
    parent(Kind::Grid { columns }, children)
}

/// Rows below each other whose parts line up in columns, each as wide as it needs to be:
/// `table(players.iter().map(|own| row((label(&own.name), text(own.kda)))).collect::<Vec<_>>())`.
/// The rows of a [`list`] line up by themselves.
pub fn table(rows: impl Children) -> View {
    parent(Kind::Table, rows)
}

/// Over each other.
pub fn stack(children: impl Children) -> View {
    parent(Kind::Stack, children)
}

/// Two parts with a handle between them; the first gets this share of the width.
pub fn split(share: f32, first: impl IntoView, second: impl IntoView) -> View {
    parent(Kind::Split { share }, [first.into_view(), second.into_view()])
}

/// Scrolls when it is higher than its space.
pub fn scroll(children: impl Children) -> View {
    parent(Kind::Scroll, children).grow()
}

/// A surface with padding.
pub fn card(children: impl Children) -> View {
    parent(Kind::Card, children)
}

/// A headed part of a page.
pub fn section(title: impl Into<String>, children: impl Children) -> View {
    parent(Kind::Section { title: title.into() }, children)
}

/// A line of a settings page: its name on the left, the control on the right. `.hint(..)` says
/// more below the name.
pub fn setting(label: impl Into<String>, control: impl IntoView) -> View {
    parent(Kind::Setting { label: label.into() }, control)
}

/// Pushes its neighbours apart.
pub fn spacer() -> View {
    View::of(Kind::Spacer)
}

/// A thin line between two parts.
pub fn divider() -> View {
    View::of(Kind::Divider)
}

/// Words, over as many lines as they need.
pub fn text(text: impl Into<String>) -> View {
    styled(text, TextStyle::Body)
}

fn styled(text: impl Into<String>, style: TextStyle) -> View {
    View::of(Kind::Text { text: text.into(), style })
}

/// Words that explain, a size smaller.
pub fn small(text: impl Into<String>) -> View {
    styled(text, TextStyle::Small)
}

/// The name of a row.
pub fn label(text: impl Into<String>) -> View {
    styled(text, TextStyle::Label)
}

/// The head of a card.
pub fn heading(text: impl Into<String>) -> View {
    styled(text, TextStyle::Heading)
}

/// The head of a page.
pub fn title(text: impl Into<String>) -> View {
    styled(text, TextStyle::Title)
}

/// One big number.
pub fn display(text: impl Into<String>) -> View {
    styled(text, TextStyle::Display)
}

/// One of the app's icons: `icon(Icon::TROPHY)`.
pub fn icon(icon: Icon) -> View {
    View::of(Kind::Icon(icon))
}

/// A picture: `picture(asset("pictures/ahri.png")).size(48.0)`.
pub fn picture(picture: Picture) -> View {
    View::of(Kind::Picture(picture))
}

/// A picture of the package: `asset("pictures/ahri.png")`.
pub fn asset(path: impl Into<String>) -> Picture {
    Picture::Asset(path.into())
}

/// The first letters of a name, for a face whose picture is not here (yet):
/// `picture(letters("Ahri")).round()`.
pub fn letters(name: impl Into<String>) -> Picture {
    Picture::Letters(name.into())
}

/// A small rounded word.
pub fn chip(text: impl Into<String>) -> View {
    View::of(Kind::Chip { text: text.into(), icon: None })
}

/// A big number and what it counts.
pub fn stat(value: impl ToString, label: impl Into<String>) -> View {
    View::of(Kind::Stat { value: value.to_string(), label: label.into() })
}

/// How far something is, 0 to 1; `None` only runs.
pub fn progress(part: impl Into<Option<f32>>) -> View {
    View::of(Kind::Progress(part.into()))
}

/// Stands for content that is on its way.
pub fn skeleton() -> View {
    View::of(Kind::Skeleton)
}

/// Nothing here yet, and what to do about it.
pub fn empty(icon: Icon, title: impl Into<String>, text: impl Into<String>) -> View {
    View::of(Kind::Empty { icon, title: title.into(), text: text.into() })
}

/// A QR code, dark on light in every theme.
pub fn qr(data: impl Into<String>) -> View {
    View::of(Kind::Qr(data.into()))
}

/// A drawing of your own, scaled to the space it gets.
pub fn drawing(drawing: Drawing) -> View {
    View::of(Kind::Drawing(drawing))
}

/// Does something: `button("Reload").on_click(Self::reload)`.
pub fn button(label: impl Into<String>) -> View {
    let (icon, weight, is_busy) = (None, Weight::Normal, false);
    View::of(Kind::Button { label: label.into(), icon, weight, is_busy })
}

/// Opens an address in the browser.
pub fn link(label: impl Into<String>, url: impl Into<String>) -> View {
    let url = url.into();
    let open: Handler = Rc::new(move |_, _| {
        crate::app::open_url(url.as_str());
        None
    });
    View::of(Kind::Link { label: label.into() }).handled(On::Click, open)
}

/// A switch that follows a value of the add-on. This and every control below also takes a plain
/// value, `toggle(&is_on).on_change(Self::switched)`, for what is kept somewhere else.
pub fn toggle(value: &impl Bind<bool>) -> View<bool> {
    let is_on = value.bound();
    View::of(Kind::Toggle { label: String::new(), is_on }).follows(value)
}

/// A switch without a value of its own: `switch(is_on).on_change(Self::switched)`.
pub fn switch(is_on: bool) -> View<bool> {
    View::of(Kind::Toggle { label: String::new(), is_on })
}

/// A box to check that follows a value.
pub fn check(label: impl Into<String>, value: &impl Bind<bool>) -> View<bool> {
    let is_on = value.bound();
    View::of(Kind::Check { label: label.into(), is_on }).follows(value)
}

/// A line to type in that follows a value. The app keeps the text while the user types, so
/// typing never waits for the add-on.
pub fn field(value: &impl Bind<String>) -> View<String> {
    text_field(value.bound()).follows(value)
}

/// A line to type in without a value of its own; [`View::on_submit`] gets the text.
pub fn text_field(text: impl Into<String>) -> View<String> {
    View::of(Kind::Field {
        text: text.into(),
        placeholder: String::new(),
        is_secret: false,
        lines: 0,
        suggestions: Vec::new(),
        takes_focus: false,
        icon: None,
    })
}

/// A number with its two arrows that follows a value.
pub fn number(value: &impl Bind<f64>, range: std::ops::RangeInclusive<f64>) -> View<f64> {
    let (min, max) = range.into_inner();
    let value_now = value.bound();
    View::of(Kind::Number { value: value_now, min, max, step: 1.0, unit: String::new() })
        .follows(value)
}

/// A slider that follows a value.
pub fn slider(value: &impl Bind<f64>, range: std::ops::RangeInclusive<f64>) -> View<f64> {
    let (min, max) = range.into_inner();
    let value_now = value.bound();
    View::of(Kind::Slider { value: value_now, min, max, step: 1.0, unit: String::new() })
        .follows(value)
}

/// What a list of choices starts with.
fn choices(own: impl IntoIterator<Item = impl Into<Choice>>) -> Vec<Choice> {
    own.into_iter().map(Into::into).collect()
}

fn place(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(u32::MAX)
}

/// One of several, from a list that opens; the value is the place in the choices.
pub fn select(
    own: impl IntoIterator<Item = impl Into<Choice>>,
    chosen: impl Into<Option<usize>>,
) -> View<usize> {
    View::of(Kind::Select { choices: choices(own), chosen: chosen.into().map(place) })
}

/// One of a few, side by side.
pub fn segments(
    own: impl IntoIterator<Item = impl Into<Choice>>,
    value: &impl Bind<usize>,
) -> View<usize> {
    let chosen = Some(place(value.bound()));
    View::of(Kind::Segments { choices: choices(own), chosen }).follows(value)
}

/// The heads of a page's parts; the value is the place of the open one.
pub fn tabs(
    own: impl IntoIterator<Item = impl Into<Choice>>,
    value: &impl Bind<usize>,
) -> View<usize> {
    View::of(Kind::Tabs { choices: choices(own), chosen: place(value.bound()) }).follows(value)
}

/// A button that opens entries.
pub fn menu(label: impl Into<String>, own: impl IntoIterator<Item = Entry>) -> View {
    View::of(Kind::Menu { label: label.into(), icon: None, entries: Vec::new() }).menu(own)
}

/// Many rows of one height. Only those in view are made: `list(all.len(), 56.0, |at| row(..))`.
pub fn list<I: IntoView>(count: usize, row_height: f32, make: impl Fn(usize) -> I) -> View {
    keyed_list("list", count, row_height, make)
}

/// [`list`] with a name, for a view with more than one.
pub fn keyed_list<I: IntoView>(
    key: &str,
    count: usize,
    row_height: f32,
    make: impl Fn(usize) -> I,
) -> View {
    let (first, wanted) = run::rows_of(key);
    let first = (first as usize).min(count);
    let rows: Vec<View> =
        (first..count.min(first + wanted as usize)).map(|at| make(at).into_view()).collect();
    let kind = Kind::List { count: place(count), row_height, first: place(first) };
    parent(kind, rows).key(key).grow().handled(On::Change, run::rows_handler(key.to_owned()))
}

/// A line of a list or a tree; `lines` are the lines below it, which the app folds.
pub fn item(label: impl Into<String>, lines: impl Children) -> View {
    let (icon, trailing, starts_closed) = (None, String::new(), false);
    parent(Kind::Item { label: label.into(), icon, trailing, starts_closed }, lines)
}

/// Parts the user moves and sizes, on a board of `size` in units of your own. The app does the
/// dragging and says where a part ends (`on_place`).
pub fn board(size: [f32; 2], parts: impl IntoIterator<Item = BoardPart>) -> View<Placed> {
    let parts = parts.into_iter().collect();
    let (picked, may_overlap) = (String::new(), false);
    View::of(Kind::Board { size, step: 0.0, parts, picked, may_overlap })
}

/// A part of a [`board`]: its key, what a screen reader calls it, its corner, its size and what it
/// looks like.
pub fn board_part(
    (key, label): (impl Into<String>, impl Into<String>),
    at: [f32; 2],
    size: [f32; 2],
    drawing: Drawing,
) -> BoardPart {
    let (key, label) = (key.into(), label.into());
    BoardPart { key, label, at, size, least: size, sizing: Sizing::No, drawing }
}

/// Rows to pick from while typing. The app narrows them, so typing never waits.
pub fn picker(
    placeholder: impl Into<String>,
    rows: impl IntoIterator<Item = PickRow>,
) -> View<Picked> {
    let rows = rows.into_iter().collect();
    View::of(Kind::Picker { rows, placeholder: placeholder.into(), create: None })
}

/// A row of a [`picker`]; `is_on` is `None` when it holds for some of what this is about.
pub fn pick_row(
    key: impl ToString,
    label: impl Into<String>,
    is_on: impl Into<Option<bool>>,
) -> PickRow {
    let (key, label, is_on) = (key.to_string(), label.into(), is_on.into());
    PickRow { key, label, is_on, ..PickRow::default() }
}

/// Clips as the library shows them, with their pictures and menus.
pub fn clips(clips: impl IntoIterator<Item = ClipId>) -> View {
    View::of(Kind::Clips { clips: clips.into_iter().collect(), in_one_line: false })
}

/// The app's player with a clip.
pub fn player(clip: ClipId) -> View {
    View::of(Kind::Player(clip))
}

/// The clip a place is about.
pub(crate) fn clip_of(subject: &Subject) -> Option<&Clip> {
    match subject {
        Subject::Clip(clip) => Some(clip),
        Subject::Clips(clips) => clips.first(),
        _ => None,
    }
}

//! What each [`Kind`] is: one module per kind, or per small family that shares its arithmetic.
//!
//! **A new kind.** Write a module with a type that has [`Widget`], which gives no answer by itself,
//! and lead to it from [`widget!`], the one `match` over all kinds. Until then nothing here
//! compiles. How the words of a kind are found and what of it counts towards a view's limits stands
//! in the contract (`Node::words`, `limits`): the host needs them without this crate.
//!
//! What only a painter knows, how large the app's own button is and how it is drawn, is a kind of
//! [`own`]: its size and its drawing come from [`Stage::own_wide`], [`Stage::own_high`] and
//! [`Stage::own`].

pub(crate) mod board;
pub(crate) mod chip;
pub(crate) mod column;
pub(crate) mod columns;
pub(crate) mod divider;
pub(crate) mod drawing;
pub(crate) mod empty;
pub(crate) mod grid;
pub(crate) mod icon;
pub(crate) mod item;
pub(crate) mod list;
pub(crate) mod nothing;
pub(crate) mod own;
pub(crate) mod picture;
pub(crate) mod progress;
pub(crate) mod qr;
pub(crate) mod row;
pub(crate) mod scroll;
pub(crate) mod section;
pub(crate) mod setting;
pub(crate) mod skeleton;
pub(crate) mod split;
pub(crate) mod stack;
pub(crate) mod stat;
pub(crate) mod table;
pub(crate) mod text;
pub(crate) mod wrap;

use backspin_contract::view::{Kind, Look, Node};

use crate::geometry::Rect;
use crate::id::Id;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::View;

/// What a kind is in every view, before anything is measured.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Nature {
    /// Between its children and around them, where its look names nothing.
    pub gap: f32,
    pub pad: f32,
    /// As wide as the column it stands in; else as wide as it likes.
    pub is_block: bool,
    /// In a line of words what follows it starts right where it ends, not at a whole point.
    pub is_exact: bool,
    /// In a wider room it stands at its start, as wide as it likes, unless its look gives it more.
    pub hugs: bool,
    pub gives: Gives,
    pub stands: Stands,
    pub in_card: InCard,
}

/// Whether it takes what is left of a room, higher or lower than it is by itself.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Gives {
    /// It scrolls where that is lower.
    Way,
    /// It is drawn smaller there, all of it.
    Size,
    /// Where one of its parts does.
    WithParts,
    /// The painter knows ([`Stage::own_gives_way`]).
    AsItIs,
}

/// Whether it can stand in a card of a settings page (`column`).
#[derive(Clone, Copy, Debug)]
pub(crate) enum InCard {
    /// It is a row of one wherever it stands.
    Row,
    /// Between the rows of one, and alone elsewhere.
    Between,
    Never,
}

/// What lies under it, and who answers the hand on it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Stands {
    /// One of the app's controls, which answers itself.
    Control,
    /// A line that answers itself.
    Line,
    /// On a plate that shows while it is selected or a hand is over what can be clicked.
    Plate,
    /// Answers as on a plate, and shows none.
    Bare,
    /// On a card.
    Card,
    /// On one of the cards that stand over the app.
    Surface,
}

/// Where a node is drawn: `rect` is without its pad, except for one that answers itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Here<'d> {
    pub node: &'d Node,
    pub id: Id,
    pub rect: Rect,
    /// Itself, when it can be clicked: a screen reader has heard its words then.
    pub owner: Option<Owner>,
    /// The corners the add-on names, for what fills all of its room.
    pub corners: Option<[u8; 4]>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Owner {
    pub id: Id,
    pub is_hovered: bool,
}

/// Every question about a kind (module doc). None has an answer by itself.
pub(crate) trait Widget {
    fn nature(&self, node: &Node) -> Nature;

    /// As wide as it likes, without its pad; `is_exact` for one whose [`Nature::is_exact`] says so,
    /// and then its parts too.
    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        is_exact: bool,
    ) -> f32;

    /// As narrow as it can still be read, with its pad.
    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32;

    /// How high it is `width` wide, both without its pad.
    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        width: f32,
    ) -> f32;

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>);

    /// What stands for it in a picture without hands, `None` for nothing (`crate::plain`). `look`
    /// is its own, and may be changed.
    fn plain(&self, look: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)>;
}

/// Runs `$run` with the [`Widget`] of `$node`'s kind as `$own`: the only `match` over all kinds.
macro_rules! widget {
    ($node:expr, $own:ident => $run:expr) => {{
        use backspin_contract::view::Kind;

        use $crate::kind::{
            board::Board,
            chip::Chip,
            column::{Card, Column},
            columns::Columns,
            divider::Divider,
            drawing::Drawing,
            empty::Empty,
            grid::Grid,
            icon::Icon,
            item::Item,
            list::List,
            nothing::{Nothing, Spacer},
            own::{Area, Clips, Control, Finds, Player, Sentence, Shelf, Surface, Tick},
            picture::Picture,
            progress::Progress,
            qr::Qr,
            row::Row,
            scroll::Scroll,
            section::Section,
            setting::{Message, Reading, Setting},
            skeleton::Skeleton,
            split::Split,
            stack::Stack,
            stat::Stat,
            table::Table,
            text::{ShownCount, Text},
            wrap::Wrap,
        };

        macro_rules! run {
            ($widget:expr) => {{
                let $own = $widget;
                $run
            }};
        }
        match &$node.kind {
            Kind::Nothing | Kind::Newer | Kind::Arranged(_) => run!(Nothing),
            Kind::Spacer => run!(Spacer),
            Kind::Divider => run!(Divider),
            Kind::Row => run!(Row),
            Kind::Column | Kind::Titled { .. } | Kind::Sheet(_) => run!(Column),
            Kind::Wrap => run!(Wrap),
            Kind::Grid { columns } => run!(Grid { columns: *columns }),
            Kind::Table => run!(Table),
            Kind::Stack => run!(Stack),
            Kind::Split { share, is_down, least } => {
                run!(Split { share: *share, is_down: *is_down, least: *least })
            }
            Kind::Columns { least } => run!(Columns { least: *least }),
            Kind::Scroll => run!(Scroll),
            Kind::Card => run!(Card),
            Kind::Surface => run!(Surface),
            Kind::Section { title } => run!(Section { title }),
            Kind::Setting { label } => run!(Setting { label }),
            Kind::Message { .. } => run!(Message),
            Kind::Figures(_) | Kind::Meter { .. } | Kind::Level(_) => run!(Reading),
            Kind::Text { text, style, runs } => run!(Text { words: text, style: *style, runs }),
            Kind::ShownCount => run!(ShownCount),
            Kind::Icon(icon) => run!(Icon(icon)),
            Kind::Picture(picture) => run!(Picture(picture)),
            Kind::Chip { text, icon } => run!(Chip { text, icon: icon.as_ref() }),
            Kind::Stat { value, label } => run!(Stat { value, label }),
            Kind::Progress(part) => run!(Progress(*part)),
            Kind::Skeleton => run!(Skeleton),
            Kind::Empty { icon, title, text } => run!(Empty { icon, title, text }),
            Kind::Qr(data) => run!(Qr(data)),
            Kind::Drawing(drawing) => run!(Drawing(drawing)),
            Kind::Board { size, .. } => run!(Board { size: *size }),
            Kind::Button { .. }
            | Kind::Link { .. }
            | Kind::Toggle { .. }
            | Kind::Check { .. }
            | Kind::Number { .. }
            | Kind::Rate { .. }
            | Kind::Hour(_)
            | Kind::Flash { .. }
            | Kind::Slider { .. }
            | Kind::Segments { .. }
            | Kind::Menu { .. } => run!(Control::AS_IT_IS),
            Kind::Field { lines, .. } => run!(Control::field(*lines)),
            Kind::Secret { .. } => run!(Control::field(1)),
            Kind::Select { .. } => run!(Control::SELECT),
            Kind::Tabs { .. } => run!(Control::TABS),
            Kind::Item { label, icon, trailing, .. } => {
                run!(Item { label, icon: icon.as_ref(), trailing })
            }
            Kind::Shelf { .. } => run!(Shelf),
            Kind::Tick { .. } | Kind::Opener { .. } => run!(Tick),
            Kind::Tokens { .. } | Kind::Finder { .. } | Kind::Picker { .. } => {
                run!(Finds { is_finder: matches!(&$node.kind, Kind::Finder { .. }) })
            }
            Kind::Sentence { .. } => run!(Sentence),
            Kind::List { count, row_height, first, heights, heads, has_head } => {
                run!(List {
                    count: *count,
                    row_height: *row_height,
                    first: *first,
                    heights,
                    heads,
                    has_head: *has_head,
                })
            }
            Kind::Clips { clips, in_one_line } => {
                run!(Clips { clips, in_one_line: *in_one_line })
            }
            Kind::Player { clip, key, part } => {
                run!(Player { clip: *clip, part: *part, is_steered: !key.is_empty() })
            }
            Kind::Region { .. } | Kind::Original | Kind::Added | Kind::Guest(_) => run!(Area),
        }
    }};
}
pub(crate) use widget;

pub(crate) fn nature(node: &Node) -> Nature {
    widget!(node, own => own.nature(node))
}

impl Nature {
    /// A block of words, pictures or parts: what most kinds are, to be changed by name.
    pub const BLOCK: Self = Self {
        gap: crate::look::MEDIUM,
        pad: 0.0,
        is_block: true,
        is_exact: false,
        hugs: false,
        gives: Gives::WithParts,
        stands: Stands::Plate,
        in_card: InCard::Never,
    };
}

/// The width of the widest child: of a kind that puts its children below or over each other.
pub(crate) fn widest<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
) -> f32 {
    let all = view.children(node, id).into_iter();
    all.map(|(at, id)| view.wide(on, at, id)).fold(0.0, f32::max)
}

/// The least width of such a kind, with its pad.
pub(crate) fn least_of_widest<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
) -> f32 {
    let pad = view.own(node).pad.across();
    let all = view.children(node, id).into_iter();
    all.map(|(at, id)| view.least(on, at, id)).fold(0.0, f32::max) + pad
}

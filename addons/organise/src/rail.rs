//! The list left of the wall: the collections as a tree. What a line does with a click, the keys
//! and a drag is the app's; what may go where is the tree's.

use backspin::contract::view::EmptyWall;
use backspin::prelude::*;

use crate::index::Index;
use crate::tree::{Collection, Id, Refusal, Tree};
use crate::{Filing, Organise};

impl Organise {
    pub(crate) fn rail(&self) -> View {
        let index = self.index();
        let lines = self.shelf.read(|shelf| self.lines(&shelf.tree, None, &index));
        let names = Shelf {
            one: t!("field.collection").into(),
            all: t!("any.collection").into(),
            show: t!("head.show_rail").into(),
            hide: t!("collections.hide_tip").into(),
            naming: t!("collections.name").into(),
        };
        let new = Self::create.with(None);
        let button = button("").icon(Icon::PLUS).quiet().hint(t!("collections.new_tip"));
        let list = shelf(names, lines).tools(button.on_click(new.clone()));
        // Without a list of collections the key says nothing, as the button does.
        if self.can_change() {
            list.menu([entry(t!("collections.new_name"), new).key("Ctrl+N")])
        } else {
            list
        }
    }

    /// What a click on the line of `id` puts on the wall.
    pub(crate) fn shows(&self, id: Id) -> Shows {
        let index = self.index();
        self.shelf.read(|shelf| self.shown(&shelf.tree, id, &index))
    }

    fn shown(&self, tree: &Tree, id: Id, index: &Index) -> Shows {
        let name = tree.get(id).map(|own| own.name.clone()).unwrap_or_default();
        let empty = EmptyWall {
            icon: Some(Icon::STACK),
            title: t!("collections.empty.title", name = &name),
            text: t!("collections.empty.detail", name),
            way: t!("collections.empty.way").into(),
        };
        Shows {
            title: tree.path(id),
            clips: index.clips(id, self.has_inside(id)).to_vec(),
            key: id.to_string(),
            empty: Some(Box::new(empty)),
            ..Shows::default()
        }
    }

    fn lines(&self, tree: &Tree, parent: Option<Id>, index: &Index) -> Vec<View> {
        let naming = self.naming.get();
        let line = |own: &Collection| {
            let (id, path) = (own.id, tree.path(own.id));
            let count = index.clips(id, true).len();
            let tools = (
                button("")
                    .icon(Icon::PLUS)
                    .quiet()
                    .hint(t!("collections.sub_tip"))
                    .on_click(Self::create.with(Some(id))),
                menu("", Self::entries(id)).icon(Icon::DOTS_THREE).hint(t!("collections.more_tip")),
            );
            let line = item(&own.name, self.lines(tree, Some(id), index))
                .key(id)
                .named(format!("{}, {}", own.name, t!("clips", count)))
                .icon(if own.rules.is_some() { Icon::FUNNEL_SIMPLE } else { Icon::STACK })
                .trailing(count)
                .showing(self.shown(tree, id, index))
                .tools(tools)
                .menu(Self::entries(id))
                .renamed(Self::rename.with(id))
                .renaming(naming == Some(id));
            drops(line, tree, own, &path)
        };
        tree.children(parent).map(line).collect()
    }

    fn add_clips(&self, id: Id, clips: Vec<ClipId>) -> Result {
        self.file(&clips, Filing::into(id))
    }

    /// Clips dropped with Shift: they leave the collection the wall shows.
    fn move_clips(&self, id: Id, moved: Moved) -> Result {
        let from = moved.from.parse().ok().filter(|from| *from != id);
        self.file(&moved.clips, Filing { into: Some(id), out_of: from })
    }

    fn put(&self, target: Id, carried: Carried) -> Result {
        let id = carried.item.parse()?;
        self.change(|tree| tree.put(id, carried.spot, target))
    }

    /// What can be done with a collection, on its line and in its head.
    pub(crate) fn entries(id: Id) -> [Entry; 3] {
        [
            entry(t!("collections.rename"), Self::start_rename.with(id)).key("F2"),
            entry(t!("collections.new_sub"), Self::create.with(Some(id))).key("Ctrl+Shift+N"),
            entry(t!("collections.delete"), Self::delete.with(id)).key("Del").danger(),
        ]
    }
}

/// What can be dropped on the line of `own`, and why something cannot.
fn drops(line: View, tree: &Tree, own: &Collection, path: &str) -> View {
    let id = own.id;
    let clips = |moving: bool| {
        let path = path.to_owned();
        move |count: usize| t!("collections.drop.clips", moving, count, path = &path)
    };
    let around: Vec<Id> = tree.up_from(id).map(|own| own.id).collect();
    let cycle = Refusal::IntoItself.to_string();
    let line = line
        .takes_clips(clips(false), Organise::add_clips.with(id))
        .moves_clips(clips(true), Organise::move_clips.with(id))
        .drags(id)
        .takes_items(t!("collections.drop.into", path), Organise::put.with(id))
        .takes_beside(t!("collections.drop.here"))
        .refuses(&around, false, &cycle)
        .refuses(around.iter().skip(1), true, &cycle);
    let line = taken(tree, Some(id)).fold(line, |line, (same, why)| line.refuses(same, false, why));
    taken(tree, own.parent).fold(line, |line, (same, why)| line.refuses(same, true, why))
}

/// For each collection in `parent` those that cannot join it because they are called the same, and
/// why.
fn taken(tree: &Tree, parent: Option<Id>) -> impl Iterator<Item = (Vec<Id>, String)> {
    tree.children(parent).filter_map(|own| {
        let lower = own.name.to_lowercase();
        let others = tree.collections.iter().filter(|other| other.id != own.id);
        let same = others.filter(|other| other.name.to_lowercase() == lower).map(|other| other.id);
        let same: Vec<Id> = same.collect();
        (!same.is_empty()).then(|| (same, Refusal::Taken(own.name.clone()).to_string()))
    })
}

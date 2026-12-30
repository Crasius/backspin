//! The list left of the wall: the collections as a tree. What a line does with a click, the keys
//! and a drag is the app's; what may go where is the tree's.

use std::collections::HashMap;

use backspin::contract::view::EmptyWall;
use backspin::prelude::*;

use crate::index::Index;
use crate::tree::{Collection, Id, Refusal, Tree};
use crate::{Filing, Organise};

/// What every line of the list is made from.
struct Rail<'shelf> {
    tree: &'shelf Tree,
    index: &'shelf Index,
    taken_names: TakenNames,
}

impl Organise {
    pub(crate) fn rail(&self) -> View {
        let index = self.index();
        let lines = self.shelf.read(|shelf| {
            let taken_names = TakenNames::of(&shelf.tree);
            self.lines(&Rail { tree: &shelf.tree, index: &index, taken_names }, None)
        });
        let names = Shelf {
            one: t!("field.collection").into(),
            all: t!("any.collection").into(),
            show: t!("head.show_rail").into(),
            hide: t!("collections.hide_tip").into(),
            naming: t!("collections.name").into(),
        };
        let create_at_top = Self::create_collection.with(None);
        let new_button = button("")
            .icon(Icon::PLUS)
            .quiet()
            .hint(t!("collections.new_tip"))
            .on_click(create_at_top.clone());
        let list = shelf(names, lines).tools(new_button);
        // Without a list of collections the key says nothing, as the button does.
        if self.can_change() {
            list.menu([entry(t!("collections.new_name"), create_at_top).key("Ctrl+N")])
        } else {
            list
        }
    }

    /// What a click on the line of `id` puts on the wall: these clips under the words of
    /// [`wall_of`].
    pub(crate) fn clips_in(&self, id: Id) -> Vec<ClipId> {
        self.index().clips(id, self.has_clips_from_inside(id)).to_vec()
    }

    /// A line for each collection in `parent`, with those inside it as lines of its own.
    fn lines(&self, rail: &Rail, parent: Option<Id>) -> Vec<View> {
        let mut lines = Vec::new();
        for collection in rail.tree.children(parent) {
            let inside = self.lines(rail, Some(collection.id));
            lines.push(self.line(rail, collection, inside));
        }
        lines
    }

    // Not a part of `lines`: that one calls itself for each level, and an add-on's stack is small.
    #[inline(never)]
    fn line(&self, rail: &Rail, collection: &Collection, inside: Vec<View>) -> View {
        let id = collection.id;
        let count = rail.index.clip_count(id);
        let has_rules = collection.rules.is_some();
        let new_inside = button("")
            .icon(Icon::PLUS)
            .quiet()
            .hint(t!("collections.sub_tip"))
            .on_click(Self::create_collection.with(Some(id)));
        let more =
            menu("", Self::entries(id)).icon(Icon::DOTS_THREE).hint(t!("collections.more_tip"));

        let line = item(&collection.name, inside)
            .key(id)
            .named(format!("{}, {}", collection.name, t!("clips", count)))
            .icon(if has_rules { Icon::FUNNEL_SIMPLE } else { Icon::STACK })
            .trailing(count)
            .showing(wall_of(rail.tree, collection), Self::clips_in.with(id))
            .tools((new_inside, more))
            .menu(Self::entries(id))
            .on_rename(Self::rename_collection.with(id))
            .renaming(self.collection_being_named.get() == Some(id));
        drops(line, rail, collection)
    }

    fn add_clips(&self, id: Id, clip_ids: Vec<ClipId>) -> Result {
        self.file_clips(&clip_ids, Filing::into(id))
    }

    /// Clips dropped with Shift: they leave the collection the wall shows.
    fn move_clips(&self, id: Id, moved: Moved) -> Result {
        let out_of = moved.from.parse().ok().filter(|from| *from != id);
        self.file_clips(&moved.clips, Filing { into: Some(id), out_of })
    }

    fn put(&self, target: Id, carried: Carried) -> Result {
        let id = carried.item.parse()?;
        self.change_collections(|tree| tree.put(id, carried.spot, target))
    }

    /// What can be done with a collection, on its line and in its head.
    pub(crate) fn entries(id: Id) -> [Entry; 3] {
        [
            entry(t!("collections.rename"), Self::start_rename.with(id)).key("F2"),
            entry(t!("collections.new_sub"), Self::create_collection.with(Some(id)))
                .key("Ctrl+Shift+N"),
            entry(t!("collections.delete"), Self::delete_collection.with(id)).key("Del").danger(),
        ]
    }
}

/// What the wall is called while it shows `collection`, and what stands there without a clip.
pub(crate) fn wall_of(tree: &Tree, collection: &Collection) -> Shows {
    let empty = EmptyWall {
        icon: Some(Icon::STACK),
        title: t!("collections.empty.title", name = &collection.name),
        text: t!("collections.empty.detail", name = &collection.name),
        way: t!("collections.empty.way").into(),
    };
    Shows {
        title: tree.path(collection.id),
        key: collection.id.to_string(),
        empty: Some(Box::new(empty)),
        ..Shows::default()
    }
}

/// Where on a line something is dropped, as `refuses` asks for it.
const ON_LINE: bool = false;
const BESIDE_LINE: bool = true;

/// What can be dropped on the line of `collection`, and why something cannot.
fn drops(line: View, rail: &Rail, collection: &Collection) -> View {
    let id = collection.id;
    let path = &rail.tree.path(id);
    let mut line = line
        .takes_clips(
            |count| t!("collections.drop.clips", moving = false, count, path),
            Organise::add_clips.with(id),
        )
        .takes_moved_clips(
            |count| t!("collections.drop.clips", moving = true, count, path),
            Organise::move_clips.with(id),
        )
        .drags(id)
        .takes_items(t!("collections.drop.into", path), Organise::put.with(id))
        .takes_beside(t!("collections.drop.here"));

    let itself_and_outer: Vec<Id> = rail.tree.up_from(id).map(|outer| outer.id).collect();
    let outer_only = itself_and_outer.iter().skip(1);
    let into_itself = Refusal::IntoItself.to_string();
    line = line.refuses(&itself_and_outer, ON_LINE, &into_itself);
    line = line.refuses(outer_only, BESIDE_LINE, &into_itself);
    for taken in rail.taken_names.inside(Some(id)) {
        line = line.refuses(&taken.same_name, ON_LINE, &taken.reason);
    }
    for taken in rail.taken_names.inside(collection.parent) {
        line = line.refuses(&taken.same_name, BESIDE_LINE, &taken.reason);
    }
    line
}

/// The names that are taken, by the collection they stand in.
struct TakenNames(HashMap<Option<Id>, Vec<TakenName>>);

struct TakenName {
    /// The collections elsewhere that are called the same, so they cannot come here.
    same_name: Vec<Id>,
    reason: String,
}

impl TakenNames {
    /// Looks once at the whole tree. Every line asks for some of them.
    fn of(tree: &Tree) -> Self {
        let mut ids_by_name: HashMap<String, Vec<Id>> = HashMap::new();
        for collection in &tree.collections {
            ids_by_name.entry(collection.name.to_lowercase()).or_default().push(collection.id);
        }

        let mut taken_names: HashMap<Option<Id>, Vec<TakenName>> = HashMap::new();
        for collection in &tree.collections {
            let mut same_name = ids_by_name[&collection.name.to_lowercase()].clone();
            same_name.retain(|id| *id != collection.id);
            if !same_name.is_empty() {
                let reason = Refusal::Taken(collection.name.clone()).to_string();
                let taken = TakenName { same_name, reason };
                taken_names.entry(collection.parent).or_default().push(taken);
            }
        }
        Self(taken_names)
    }

    /// Those in `parent`, or at the top.
    fn inside(&self, parent: Option<Id>) -> &[TakenName] {
        self.0.get(&parent).map_or(&[], Vec::as_slice)
    }
}

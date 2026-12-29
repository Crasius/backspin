//! The list left of the wall: the collections as a tree, and the tags folded below them.

use std::fmt;

use backspin::contract::op::Target;
use backspin::contract::view::Shows;
use backspin::prelude::*;

use crate::shown::Shown;
use crate::tree::{Collection, Id, Refusal, Tree};
use crate::{Organise, tags};

/// What the wall shows of ours, as the app keeps it for us.
#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Collection(Id),
    Tag(String),
}

const TAG: &str = "tag:";

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Collection(id) => id.fmt(f),
            Self::Tag(tag) => write!(f, "{TAG}{tag}"),
        }
    }
}

impl Key {
    pub fn read(text: &str) -> Option<Self> {
        match text.strip_prefix(TAG) {
            Some(tag) => Some(Self::Tag(tag.to_owned())),
            None => text.parse().ok().map(Self::Collection),
        }
    }
}

impl Organise {
    pub(crate) fn rail(&self) -> View {
        let clips = clips::find().all();
        let naming = self.naming.get();
        let collections = self.shelf.read(|shelf| {
            let tree = &shelf.tree;
            let shown = Shown::new(tree, &clips, app::now());
            lines(tree, None, &shown, naming)
        });
        let new = button("").icon(Icon::PLUS).quiet().hint(t!("collection.new"));
        column((collections, tag_lines(&clips))).tools(new.on_click(Self::create.with(None)))
    }

    /// Shows a collection on the wall, as a click on its line does.
    pub(crate) fn show(&self, id: Id) {
        let title = self.shelf.read(|shelf| shelf.tree.path(id));
        let clips = self.shown().clips(id).to_vec();
        app::open(Target::Wall(Shows {
            title,
            clips,
            key: Key::Collection(id).to_string(),
            empty: None,
        }));
    }

    fn add_clips(&self, id: Id, clips: Vec<ClipId>) -> Result {
        self.file(&clips, Some(id), None)
    }

    /// Clips dropped with Shift: they leave what the wall shows.
    fn move_clips(&self, id: Id, moved: Moved) -> Result {
        match Key::read(&moved.from) {
            Some(Key::Collection(from)) if from != id => {
                self.file(&moved.clips, Some(id), Some(from))
            }
            Some(Key::Tag(tag)) => {
                self.file(&moved.clips, Some(id), None)?;
                tags::remove(&moved.clips, &tag);
                Ok(())
            }
            _ => self.file(&moved.clips, Some(id), None),
        }
    }

    fn put(&self, target: Id, carried: Carried) -> Result {
        let id = carried.item.parse().context(t!("rail.only_collections"))?;
        self.change(|tree| tree.put(id, carried.spot, target))
    }

    /// What can be done with a collection, on its line and in its head.
    pub(crate) fn entries(id: Id) -> [Entry; 3] {
        [
            entry(t!("collection.rename"), Self::start_rename.with(id)).key("F2"),
            entry(t!("collection.new_inside"), Self::create.with(Some(id))).key("Ctrl+Shift+N"),
            entry(t!("collection.delete"), Self::delete.with(id)).key("Del").danger(),
        ]
    }
}

fn lines(tree: &Tree, parent: Option<Id>, shown: &Shown, naming: Option<Id>) -> Vec<View> {
    let line = |own: &Collection| {
        let (id, path, clips) = (own.id, tree.path(own.id), shown.clips(own.id));
        let tools = (
            button("")
                .icon(Icon::PLUS)
                .quiet()
                .hint(t!("collection.new_inside"))
                .on_click(Organise::create.with(Some(id))),
            menu("", Organise::entries(id)).icon(Icon::DOTS_THREE).hint(t!("rail.more")),
        );
        item(&own.name, lines(tree, Some(id), shown, naming))
            .key(id)
            .icon(if own.rules.is_some() { Icon::FUNNEL_SIMPLE } else { Icon::STACK })
            .trailing(clips.len())
            .shows(Key::Collection(id), &path, clips.iter().copied())
            .tools(tools)
            .menu(Organise::entries(id))
            .renamed(Organise::rename.with(id))
            .renaming(naming == Some(id))
            .takes_clips(|_| t!("rail.add_to", path = &path), Organise::add_clips.with(id))
            .moves_clips(|_| t!("rail.move_to", path = &path), Organise::move_clips.with(id))
            .drags(id)
            .takes_items(t!("rail.move_into", path = &path), Organise::put.with(id))
            .takes_beside(t!("rail.move_here"))
            .refuses(tree.up_from(id).map(|own| own.id), None, Refusal::IntoItself.to_string())
    };
    tree.children(parent).map(line).collect()
}

/// The tags in use, folded: a click shows their clips, clips dropped on one get it.
fn tag_lines(clips: &[Clip]) -> Option<View> {
    let line = |tag: String| {
        let own: Vec<ClipId> =
            clips.iter().filter(|clip| clip.tags.contains(&tag)).map(|clip| clip.id).collect();
        let key = Key::Tag(tag.clone());
        item(&tag, ()).key(&key).trailing(own.len()).shows(key, &tag, own).takes_clips(
            |_| t!("rail.tag_with", tag = &tag),
            Organise::tag_dropped.with(tag.clone()),
        )
    };
    let lines: Vec<View> = tags::in_use(clips).into_iter().map(line).collect();
    (!lines.is_empty()).then(|| item(t!("rail.tags"), lines).key("tags").icon(Icon::TAG).closed())
}

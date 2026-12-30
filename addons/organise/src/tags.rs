//! Tags: the user's own short words on a clip.
//!
//! - **One spelling** ([`spelled`]): `Ace Attempt` and `ace-attempt` are the same. A clip holds each
//!   once and at most [`MOST`]; one that is full, or has the tag, stays as it is.
//! - **One clip** gets its tags in the panel with its details, where key T puts the keyboard into
//!   the field; **several** in a small dialog at the clip the key was pressed on.

use backspin::clips::ClipOp;
use backspin::prelude::*;

use crate::Organise;
use crate::change::{self, What};

/// The longest tag, and the most of them on one clip: they stand as chips in a small panel.
pub const MOST_CHARS: usize = 32;
pub const MOST: usize = 16;
/// How many tags the details offer with one click, and the dialog for several clips.
const SUGGESTED: usize = 3;
const SUGGESTED_FOR_MANY: usize = 5;
/// The field of that dialog, as wide as it.
const FIELD: [f32; 2] = [310.0, 34.0];

/// The part of the clip's details beside the wall.
#[derive(Default)]
pub struct Details {
    /// The clip whose field takes the keyboard.
    asked: State<Option<ClipId>>,
}

/// `raw` in the one spelling of a tag: small letters, words joined by a hyphen. `None` when
/// nothing is left of it.
pub fn spelled(raw: &str) -> Option<String> {
    let mut tag = String::new();
    let mut chars = 0;
    let mut is_gap = false;
    // White space first: a tab or a line break is a gap like a space, other control characters go.
    for own in raw.chars().filter(|own| own.is_whitespace() || !own.is_control()) {
        if own.is_whitespace() || own == '-' {
            is_gap = true;
            continue;
        }
        let gap = usize::from(is_gap && !tag.is_empty());
        let small = own.to_lowercase();
        if chars + gap + small.len() > MOST_CHARS {
            break;
        }
        if gap == 1 {
            tag.push('-');
        }
        chars += gap + small.len();
        tag.extend(small);
        is_gap = false;
    }
    (!tag.is_empty()).then_some(tag)
}

/// `tags` with those of `raw` behind them, each once, as far as a clip has room.
pub fn with(tags: &[String], raw: impl Iterator<Item = impl AsRef<str>>) -> Vec<String> {
    let mut tags = tags.to_vec();
    for tag in raw.filter_map(|raw| spelled(raw.as_ref())) {
        if tags.len() < MOST && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

/// Puts `add` on the clips and takes `remove` off them.
pub fn put(ids: Vec<ClipId>, add: Vec<String>, remove: Vec<String>) {
    change::clips(ids, What::Tags, move |ids| ClipOp::Tag {
        clips: ids.to_vec(),
        add: add.clone(),
        remove: remove.clone(),
    });
}

/// Puts a tag on the clips that have room for it.
fn add(ids: &[ClipId], raw: &str) {
    let Some(tag) = spelled(raw) else { return };
    let takes = |clip: &Clip| clip.tags.len() < MOST && !clip.tags.contains(&tag);
    let free = ids.iter().filter_map(|id| clips::get(*id)).filter(takes);
    let free: Vec<ClipId> = free.map(|clip| clip.id).collect();
    if !free.is_empty() {
        put(free, vec![tag], Vec::new());
    }
}

impl Organise {
    /// The tags in a clip's details: what it has with a field for more in one box, and what it
    /// might get.
    pub(crate) fn tags(&self, clip: &Clip) -> View {
        let (id, index) = (clip.id, self.index());
        let own = tokens(&clip.tags)
            .placeholder(t!("details.add_tag"))
            .on_submit(Self::tag.with(id))
            .on_remove(Self::untag.with(id))
            .on_leave(Self::tag_left);
        let own = if self.details.asked.get() == Some(id) { own.focused() } else { own };
        let offered = index.missing(&clip.tags).take(SUGGESTED);
        let add =
            |tag: &String| suggestion(tag).on_click(Self::tag_offered.with((id, tag.clone())));
        let offered: Vec<View> = offered.map(add).collect();
        let offered = (!offered.is_empty()).then(|| wrap(offered).gap(Space::Small));
        column((own, offered)).gap(Space::Small)
    }

    fn tag(&self, clip: ClipId, tag: String) {
        add(&[clip], &tag);
    }

    fn tag_offered(&self, (clip, tag): (ClipId, String)) {
        self.tag(clip, tag);
    }

    fn untag(&self, clip: ClipId, tag: String) {
        put(vec![clip], Vec::new(), vec![tag]);
    }

    fn tag_left(&self) {
        self.details.asked.set(None);
    }

    pub(crate) fn pick_tags(&self, clips: Vec<Clip>) {
        match clips.as_slice() {
            [] => {}
            [clip] => {
                self.details.asked.set(Some(clip.id));
                app::open_details(clip.id);
            }
            clips => {
                let clips = clips.iter().map(|clip| clip.id).collect();
                sheet::popup("", TagMany { clips, typed: State::default() });
            }
        }
    }
}

/// A tag the clip might get, for a click.
pub fn suggestion(tag: &str) -> View {
    chip(tag).key(tag).icon(Icon::PLUS)
}

/// "Add a tag to 3 clips": a field, and under it the tags used most that not all of them have.
struct TagMany {
    clips: Vec<ClipId>,
    typed: State<String>,
}

impl TagMany {
    fn submitted(&self, typed: String) {
        if !typed.trim().is_empty() {
            self.add(&typed);
        }
    }

    fn picked(&self, row: Picked) {
        self.add(&row.key);
    }

    fn add(&self, tag: &str) {
        add(&self.clips, tag);
        sheet::close();
    }
}

impl Component for TagMany {
    fn view(&self) -> View {
        let clips: Vec<Clip> = self.clips.iter().filter_map(|id| clips::get(*id)).collect();
        let count = clips.len();
        let hint = t!("select.tag_hint", count);
        let index = inject::<Organise>().index();
        let rows = index.tags.iter().filter_map(|tag| {
            let held = clips.iter().filter(|clip| clip.tags.contains(tag)).count();
            let row = pick_action(tag, tag);
            let row = if held > 0 { row.detail(t!("select.held", held, count)) } else { row };
            (held < count).then_some(row)
        });
        let rows: Vec<PickRow> = rows.take(SUGGESTED_FOR_MANY).collect();
        let field = field(&self.typed).placeholder(hint).focused().on_submit(Self::submitted);
        let field = field.width(FIELD[0]).height(FIELD[1]);
        column((field, options(rows).on_pick(Self::picked))).gap(Space::Tiny)
    }
}

impl Sheet for TagMany {}

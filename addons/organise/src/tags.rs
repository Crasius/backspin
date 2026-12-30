//! Tags: the user's own short words on a clip.
//!
//! - **One spelling** ([`normalized`]): `Ace Attempt` and `ace-attempt` are the same. A clip holds each
//!   once and at most [`MOST_TAGS`]; one that is full, or has the tag, stays as it is.
//! - **One clip** gets its tags in the panel with its details, where key T puts the keyboard into
//!   the field; **several** in a small dialog at the clip the key was pressed on.

use backspin::clips::ClipOp;
use backspin::prelude::*;

use crate::Organise;
use crate::change::{self, ClipPart};

/// The longest tag, and the most of them on one clip: they stand as chips in a small panel.
pub const MOST_CHARS: usize = 32;
pub const MOST_TAGS: usize = 16;
/// How many tags the details offer with one click, and the dialog for several clips.
const SUGGESTED: usize = 3;
const SUGGESTED_FOR_MANY: usize = 5;
/// The field of that dialog, as wide as it.
const FIELD_WIDTH: f32 = 310.0;
const FIELD_HEIGHT: f32 = 34.0;

/// The part of the clip's details beside the wall.
#[derive(Default)]
pub struct Details {
    /// The clip whose field takes the keyboard.
    focused_clip: State<Option<ClipId>>,
}

/// `raw` in the one spelling of a tag: small letters, words joined by a hyphen. `None` when
/// nothing is left of it.
pub fn normalized(raw: &str) -> Option<String> {
    let mut tag = String::new();
    let mut length = 0;
    let mut is_after_gap = false;
    // White space first: a tab or a line break is a gap like a space, other control characters go.
    let letters = raw.chars().filter(|letter| letter.is_whitespace() || !letter.is_control());
    for letter in letters {
        if letter.is_whitespace() || letter == '-' {
            is_after_gap = true;
            continue;
        }
        let needs_hyphen = is_after_gap && !tag.is_empty();
        let small_letter = letter.to_lowercase();
        length += usize::from(needs_hyphen) + small_letter.len();
        if length > MOST_CHARS {
            break;
        }
        if needs_hyphen {
            tag.push('-');
        }
        tag.extend(small_letter);
        is_after_gap = false;
    }
    (!tag.is_empty()).then_some(tag)
}

/// `tags` with those of `added` behind them, each once, as far as a clip has room.
pub fn with_added(tags: &[String], added: impl Iterator<Item = impl AsRef<str>>) -> Vec<String> {
    let mut tags = tags.to_vec();
    for tag in added.filter_map(|raw| normalized(raw.as_ref())) {
        if tags.len() < MOST_TAGS && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

/// Puts `add` on the clips and takes `remove` off them.
pub fn change_tags(clip_ids: Vec<ClipId>, add: Vec<String>, remove: Vec<String>) {
    change::change_clips(clip_ids, ClipPart::Tags, move |clip_ids| ClipOp::Tag {
        clips: clip_ids.to_vec(),
        add: add.clone(),
        remove: remove.clone(),
    });
}

/// Puts a tag on the clips that have room for it.
fn add_tag_where_free(clip_ids: &[ClipId], raw: &str) {
    let Some(tag) = normalized(raw) else { return };
    let has_room = |clip: &Clip| clip.tags.len() < MOST_TAGS && !clip.tags.contains(&tag);
    let clips = clip_ids.iter().filter_map(|id| clips::get(*id));
    let free: Vec<ClipId> = clips.filter(has_room).map(|clip| clip.id).collect();
    if !free.is_empty() {
        change_tags(free, vec![tag], Vec::new());
    }
}

/// The tags in a clip's details: what it has with a field for more in one box, and what it might
/// get.
#[component]
pub struct ClipTags {
    clip: Clip,
    suggestions: Vec<String>,
    has_keyboard: bool,
    /// The user is done with the field.
    on_leave: Output,
}

impl Component for ClipTags {
    fn view(&self) -> View {
        let field = tokens(&self.clip.tags)
            .placeholder(t!("details.add_tag"))
            .on_submit(Self::add)
            .on_remove(Self::remove)
            .on_leave(&self.on_leave);
        let field = if self.has_keyboard { field.focused() } else { field };

        let suggest = |tag: &String| suggestion(tag).on_click(Self::add.with(tag.clone()));
        let suggestions: Vec<View> = self.suggestions.iter().map(suggest).collect();
        let suggestions = (!suggestions.is_empty()).then(|| wrap(suggestions).gap(Space::Small));
        column((field, suggestions)).gap(Space::Small)
    }
}

impl ClipTags {
    fn add(&self, tag: String) {
        add_tag_where_free(&[self.clip.id], &tag);
    }

    fn remove(&self, tag: String) {
        change_tags(vec![self.clip.id], Vec::new(), vec![tag]);
    }
}

impl Organise {
    pub(crate) fn tags(&self, clip: &Clip) -> ClipTags {
        let index = self.index();
        let suggestions = index.tags_besides(&clip.tags).take(SUGGESTED);
        let has_keyboard = self.details.focused_clip.get() == Some(clip.id);
        ClipTags::new(clip.clone(), suggestions, has_keyboard).on_leave(Self::release_keyboard)
    }

    fn release_keyboard(&self) {
        self.details.focused_clip.set(None);
    }

    pub(crate) fn pick_tags(&self, clips: Vec<Clip>) {
        match clips.as_slice() {
            [] => {}
            [clip] => {
                self.details.focused_clip.set(Some(clip.id));
                app::open_details(clip.id);
            }
            clips => {
                let clip_ids = clips.iter().map(|clip| clip.id).collect();
                sheet::popup("", TagSeveral::new(clip_ids));
            }
        }
    }
}

/// A tag the clip might get, for a click.
pub fn suggestion(tag: &str) -> View {
    chip(tag).key(tag).icon(Icon::PLUS)
}

/// "Add a tag to 3 clips": a field, and under it the tags used most that not all of them have.
#[component]
struct TagSeveral {
    clip_ids: Vec<ClipId>,
    typed: State<String>,
}

impl TagSeveral {
    fn add_typed(&self, typed: String) {
        if !typed.trim().is_empty() {
            self.add_and_close(&typed);
        }
    }

    fn add_picked(&self, row: Picked) {
        self.add_and_close(&row.key);
    }

    fn add_and_close(&self, tag: &str) {
        add_tag_where_free(&self.clip_ids, tag);
        sheet::close();
    }
}

impl Component for TagSeveral {
    fn view(&self) -> View {
        let clips: Vec<Clip> = self.clip_ids.iter().filter_map(|id| clips::get(*id)).collect();
        let index = inject::<Organise>().index();
        let suggestions = index.tags.iter().filter_map(|tag| tag_row(tag, &clips));
        let rows: Vec<PickRow> = suggestions.take(SUGGESTED_FOR_MANY).collect();

        let field = field(&self.typed)
            .placeholder(t!("select.tag_hint", count = clips.len()))
            .focused()
            .on_submit(Self::add_typed)
            .width(FIELD_WIDTH)
            .height(FIELD_HEIGHT);
        column((field, options(rows).on_pick(Self::add_picked))).gap(Space::Tiny)
    }
}

impl Sheet for TagSeveral {}

/// `None` for a tag that all of the clips have.
fn tag_row(tag: &str, clips: &[Clip]) -> Option<PickRow> {
    let count = clips.len();
    let held = clips.iter().filter(|clip| clip.tags.iter().any(|held| held == tag)).count();
    let row = pick_action(tag, tag);
    match held {
        _ if held == count => None,
        0 => Some(row),
        _ => Some(row.detail(t!("select.held", held, count))),
    }
}

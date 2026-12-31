//! One open view: what is known of it, and the key it is found and kept under.

use std::sync::Arc;

use backspin_contract::Blob;
use backspin_contract::clip::Span;
use backspin_contract::limits::ANSWERS;
use backspin_contract::link::About;
use backspin_contract::message::ViewId;
use backspin_contract::place::Content;

use crate::limits::Size;

/// A view the host was told to show.
pub(super) struct Open {
    pub(super) view: ViewId,
    /// What was asked for last; the key has the subject without its moment ([`subject`]).
    pub(super) about: About,
    /// `content` is from before a pause in the asking.
    pub(super) is_old: bool,
    pub(super) asked_in: u64,
    /// The last frame in which it stood in an open menu, for one of a clip's menu; at first the one
    /// it was asked in.
    pub(super) menu_in: u64,
    /// The revision `content` answers to; zero while no action may be sent for it.
    pub(super) revision: u64,
    /// The first of those of this run that came one after the other; zero until one came.
    pub(super) first: u64,
    pub(super) content: Option<Arc<Content>>,
    /// How large `content` is, for a view.
    pub(super) size: Size,
    /// The outermost area of the app it stands in, for one that stands in any.
    pub(super) root: Option<String>,
    /// Whether the whole content was asked for again and has not come yet.
    pub(super) is_asked_again: bool,
    /// How often the add-on answered ([`super::Places::answers`]).
    pub(super) answers: u64,
    /// How much of what the user did in it the add-on is done with ([`super::Places::done_with`]).
    pub(super) done: u64,
    /// Something was done in it that the add-on has not answered.
    pub(super) has_acted: bool,
}

impl Open {
    /// Another run of the add-on begins, or another host: nothing said before counts for it.
    pub(super) fn begins_anew(&mut self) {
        self.revision = 0;
        self.first = 0;
        self.is_asked_again = false;
    }

    /// Whether it is a stretch of a layer's frames, drawn ahead of the clip.
    pub(super) const fn is_stretch(&self) -> bool {
        matches!(self.about, About::Frames { count: 2.., .. })
    }

    /// Whether the add-on has said in this run what it shows. It still has while the whole of it is
    /// on its way once more.
    pub(super) fn has_answered(&self) -> bool {
        self.revision > 0 || (self.is_asked_again && self.first > 0)
    }

    /// Whether the add-on still knows what the user could do in the answer `revision`.
    pub(super) fn knows(&self, revision: u64) -> bool {
        let is_of_this_run = self.revision > 0 && revision >= self.first;
        is_of_this_run
            && self.revision.checked_sub(revision).is_some_and(|age| age < ANSWERS as u64)
    }
}

/// Whose view it is, which one, and what it is about ([`subject`]).
pub(super) type Key = (String, String, About);

/// What a view is about whatever the moment: one frame of a layer is the same view as the next,
/// and on the screen a layer in another look is the same view as before (the doc of [`super`]). A
/// file's frames are asked for with their look: what came for another one is not theirs.
pub(super) fn subject(about: &About) -> About {
    match about {
        &About::Frames { clip, from, step_us, count, surface, .. } if surface != 0 => {
            let from = if count == 1 { Span::default() } else { from };
            About::Frames { clip, from, step_us, count, surface, drawn: Blob::default() }
        }
        about => about.clone(),
    }
}

/// Under which name a view is kept for the next start: those of the first frame that are not
/// about one clip or a stretch of frames. Of the lines of a rail the last one is kept, whichever it
/// was ([`is_of`]).
pub(super) fn kept_name((addon, contribution, about): &Key) -> Option<String> {
    let about = match about.itself() {
        About::None if matches!(about, About::Whether(_)) => "?".to_owned(),
        About::None => String::new(),
        About::Game(_) | About::Library(_) | About::Shown(_)
            if matches!(about, About::Whether(_)) =>
        {
            return None;
        }
        About::Game(game) | About::Library(game) => game.clone(),
        About::Shown(_) => "=".to_owned(),
        About::Whether(_)
        | About::Clip(_)
        | About::Clips(_)
        | About::Wall
        | About::Frames { .. }
        | About::Own(_) => return None,
    };
    (!contribution.starts_with("sheet:")).then(|| format!("{addon}/{contribution}/{about}"))
}

/// Whether `content`, kept under the name of `about`, says what is asked for: the clips of a line
/// have its key with them. What else stands for a key, a head, is not kept.
pub(super) fn is_of(content: &Content, about: &About) -> bool {
    match (about, content) {
        (About::Shown(key), Content::Clips { key: own, .. }) => own == key,
        (About::Shown(_), _) => false,
        _ => true,
    }
}

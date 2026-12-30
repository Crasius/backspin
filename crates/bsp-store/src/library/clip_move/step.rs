//! What a clip's move does next, from what its files say now: pure, so every order of steps and
//! every point a crash can leave behind is a line of a test.
//!
//! Nothing here remembers what the move did before. [`Facts`] are read from the disk when the clip's
//! turn comes, so a move that goes on after a crash decides as one that never stopped. What the disk
//! does not tell is in [`Case`]: what came of the comparison of two videos, which holds only for the
//! moment and is made again after a crash.
//!
//! X is a storage place. Y is one too, or this PC or a folder ([`Goal`]). The bytes go from where they
//! are, the video on this PC or the copy in X ([`Source`]), right to Y.
//!
//! # The copy in X goes only behind a copy of our own
//! A copy in X is deleted only when **this PC wrote the one in Y itself, from the very object X has**
//! ([`Facts::is_ours`]). So a delete always rests on a copy that is younger than what its PC knew of the
//! clip. Whatever other PCs do meanwhile, also the opposite move, one of these copies is the youngest,
//! and nobody deleted that one. A copy that was in Y before may be gone a moment after it was looked at,
//! so it lets nothing go, and a move that deletes makes one of its own beside it.
//!
//! A folder and this PC are other places: no program of ours deletes in a folder, and the videos here are
//! this PC's alone. There a file that was there before counts as well, once its bytes were compared.
//!
//! # Two videos of one clip both stay
//! A clip that was cut at one place alone is two videos: the cut there, the whole one elsewhere. Only the
//! user can say which one is wanted, so none takes the other's place and none is deleted
//! ([`Step::Differs`]). Whether two are the same their bytes say or the sums of them, never their time and
//! never their length alone: a copy that was found at a place has the clip's time.
//!
//! # To a storage place
//!
//! | The clip | Step |
//! |---|---|
//! | X has no copy (any more): in Y, or neither here nor there | [`Step::Done`], [`Step::Nowhere`] |
//! | its video here has another length than X's | [`Step::Differs`] |
//! | nothing in Y | [`Step::Carry`], from its video here, else from X |
//! | in Y, written by us from X's object | [`Step::Delete`] when X's is to go, else [`Step::Done`] |
//! | in Y from before | [`Step::Compare`] |
//! | .. and it is not there any more | [`Step::Carry`] |
//! | .. and it is another video | [`Step::Differs`] |
//! | .. and it is the same one | [`Step::Carry`] when X's is to go, else [`Step::Done`] |
//!
//! # To a folder
//! The same, but what is there and the same lets X's go. Another video there is left alone too, and the
//! clip goes beside it. A clip that is in the folder and nowhere else any more leaves the library
//! ([`Step::Leave`]).
//!
//! # To this PC
//!
//! | The clip | Step |
//! |---|---|
//! | no video here, a copy in X | [`Step::Carry`]; the video stays |
//! | its video here and a copy in X | [`Step::Compare`] |
//! | .. and it is another video | [`Step::Differs`] |
//! | .. and it is the same one | [`Step::Delete`] when X's is to go, else [`Step::Done`] |
//! | its video here, nothing in X | [`Step::Done`] |

use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::units::ByteSize;

use super::super::ClipEntry;

/// One place's copy of a clip, as the sidecar records it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub size: ByteSize,
    /// It is checked and stands for the video.
    pub stands: bool,
}

impl Held {
    pub const fn of(copy: &ClipCopy) -> Self {
        Self { size: copy.size, stands: copy.stands_for_video }
    }
}

/// What a clip's files say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The length of the video on this PC.
    pub here: Option<ByteSize>,
    pub in_x: Option<Held>,
    pub in_y: Option<Held>,
    /// This PC wrote the copy in Y from the object X has now (module doc).
    pub is_ours: bool,
    /// A place that is neither X nor Y holds a checked copy.
    pub elsewhere: bool,
}

/// A storage as it is set up now.
#[derive(Clone, Copy, Debug)]
pub struct At<'a> {
    pub addon: &'a AddonId,
    /// What copies there are recorded under; `None` while nobody knows, and then any copy of the add-on
    /// counts as one there.
    pub target: Option<&'a str>,
}

impl At<'_> {
    pub fn has(self, copy: &ClipCopy) -> bool {
        copy.addon == *self.addon && self.target.is_none_or(|target| copy.target == target)
    }
}

/// What Y is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Goal {
    /// The storage place of another add-on.
    #[default]
    Place,
    ThisPc,
    Folder,
}

/// What the move knows beside the files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Case {
    pub goal: Goal,
    /// The copies in X are to go.
    pub delete: bool,
    /// What came of the comparison, a moment ago.
    pub said: Said,
}

/// What is in Y, held against X's copy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Said {
    #[default]
    Nothing,
    /// The same video.
    Same,
    /// Another one, or nobody can tell.
    Other,
    /// Nothing is there, whatever the clip's files say.
    Gone,
}

/// Where the bytes come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Here,
    X,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The clip goes to Y, under a name of its own.
    Carry(Source),
    /// What is in Y is held against X's copy.
    Compare,
    /// X's copy goes.
    Delete,
    /// The clip leaves the library: it is only in the folder now.
    Leave,
    Done,
    /// Two of its videos are not the same: every copy stays.
    Differs,
    /// The clip has neither its video here nor a checked copy in X.
    Nowhere,
}

impl Facts {
    /// The facts of `entry`, its video on this PC when it `is_here`, for a move from `x` to `y`, where that
    /// is a storage, as far as its files tell without the two places.
    pub fn of(entry: &ClipEntry, is_here: bool, (x, y): (At<'_>, Option<At<'_>>)) -> Self {
        let here = is_here.then_some(entry.size);
        let copies = &entry.sidecar.copies;
        let held = |at: At<'_>| {
            let own = copies.iter().filter(|copy| at.has(copy));
            own.max_by_key(|copy| (copy.stands_for_video, copy.recorded)).map(Held::of)
        };
        let is_other = |copy: &&ClipCopy| !x.has(copy) && y.is_none_or(|y| !y.has(copy));
        let elsewhere = copies.iter().filter(is_other).any(|copy| copy.stands_for_video);
        Self { here, in_x: held(x), in_y: y.and_then(held), is_ours: false, elsewhere }
    }

    /// Whether Y seems to have the clip already: for the user, before anybody asked Y.
    pub fn is_in_y(&self) -> bool {
        let x = self.in_x.filter(|x| x.stands);
        self.in_y.is_some_and(|y| y.stands && x.is_none_or(|x| x.size == y.size))
    }

    /// Whether a move takes the clip: X holds a checked copy.
    pub fn moves(&self) -> bool {
        self.in_x.is_some_and(|x| x.stands)
    }

    pub fn next(&self, case: Case) -> Step {
        let source = if self.here.is_some() { Source::Here } else { Source::X };
        let Some(x) = self.in_x.filter(|x| x.stands) else { return self.without_x(case) };
        let gone = if case.delete { Step::Delete } else { Step::Done };
        if case.goal == Goal::ThisPc {
            return match (self.here, case.said) {
                (None, _) => Step::Carry(Source::X),
                (Some(_), Said::Same) => gone,
                (Some(here), Said::Nothing) if here == x.size => Step::Compare,
                (Some(_), _) => Step::Differs,
            };
        }
        if self.here.is_some_and(|here| here != x.size) {
            return Step::Differs;
        }
        let Some(y) = self.in_y else { return Step::Carry(source) };
        let is_folder = case.goal == Goal::Folder;
        if self.is_ours && y.stands {
            return gone;
        }
        match case.said {
            Said::Nothing => Step::Compare,
            Said::Same if y.stands && (is_folder || !case.delete) => gone,
            Said::Other if !is_folder => Step::Differs,
            Said::Same | Said::Other | Said::Gone => Step::Carry(source),
        }
    }

    /// X has no copy that counts: it went as it should, or somebody else took it away.
    fn without_x(&self, case: Case) -> Step {
        let is_in_y = self.in_y.is_some_and(|y| y.stands);
        // With the copy that was to go went the last of the clip in the library.
        let is_last = self.here.is_none() && !self.elsewhere && case.delete;
        match (case.goal, self.here) {
            (Goal::Folder, _) if is_in_y && is_last => Step::Leave,
            (Goal::ThisPc, Some(_)) => Step::Done,
            (_, _) if is_in_y => Step::Done,
            (Goal::Place | Goal::Folder, Some(_)) => Step::Carry(Source::Here),
            (_, None) => Step::Nowhere,
        }
    }
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;

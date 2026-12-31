//! The library: find clips, and change what is known about them.
//!
//! ```ignore
//! let evening = clips::find().game("cs2").since(run.started).all();
//! clip.tag("ace");
//! clip.set_fact(&Match { .. });                 // your own type, kept with the clip
//! let game = clip.fact::<Match>();
//! let game = clip.fact_from::<Match>("league");  // what another add-on wrote
//! ```
//!
//! A view that reads clips is drawn again when they change.

use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId, Described, Moment, Span, Time};
use backspin_contract::op::{Answer, Media, Op, Query, Question};
use backspin_contract::view::Picture;
use backspin_contract::{Blob, decode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::every;
use crate::media::File;
use crate::run;

pub use backspin_contract::op::ClipOp;
pub use backspin_macros::fact;

/// Something an add-on knows about a clip, kept with it for good: it moves with the clip to a
/// storage and stays when the add-on goes. `#[fact]` writes it.
pub trait Fact: Serialize + DeserializeOwned + 'static {
    /// Its name; the add-on's own id stands before it on the disk.
    const NAME: &'static str;
}

/// The clip of an id, if it is still there.
pub fn get(id: ClipId) -> Option<Clip> {
    match run::ask(Question::Clip(id)) {
        Answer::Clip(clip) => clip.map(|clip| *clip),
        _ => None,
    }
}

/// What the clips are described by, in the user's language: the kinds of their moments, and what a
/// game said of their sessions.
pub fn described() -> Described {
    match run::ask(Question::Described) {
        Answer::Described(own) => *own,
        _ => Described::default(),
    }
}

/// Looks for clips: `clips::find().game("cs2").favourites().all()`. The newest come first.
pub fn find() -> Find {
    Find(Query::default())
}

/// Every clip, the newest first, for what is worked out of the whole library. The add-on holds
/// them from the first call on, and a change reads only the clips it is about again.
pub fn every() -> Rc<Vec<Clip>> {
    every::now()
}

/// A search in the library.
#[derive(Clone, Debug, Default)]
#[must_use = "`.all()` runs the search"]
pub struct Find(Query);

impl Find {
    pub fn game(mut self, game: impl Into<String>) -> Self {
        self.0.game = Some(game.into());
        self
    }

    /// From this moment on.
    pub fn since(mut self, time: Time) -> Self {
        self.0.from = Some(time);
        self
    }

    /// Up to this moment, with those of the moment itself.
    pub fn until(mut self, time: Time) -> Self {
        self.0.to = Some(time);
        self
    }

    /// Before this moment: what belongs to the week that begins then is left out.
    pub fn before(self, time: Time) -> Self {
        self.until(Time(time.0 - 1))
    }

    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.0.tag = Some(tag.into());
        self
    }

    pub fn favourites(mut self) -> Self {
        self.0.only_favourites = true;
        self
    }

    /// Only clips of which this add-on knows this fact.
    pub fn with_fact<F: Fact>(mut self) -> Self {
        self.0.fact = Some(format!("{}/{}", crate::id(), F::NAME));
        self
    }

    pub fn at_most(mut self, count: u32) -> Self {
        self.0.limit = Some(count);
        self
    }

    pub fn all(self) -> Vec<Clip> {
        match run::ask(Question::Clips(self.0)) {
            Answer::Clips(clips) => clips,
            _ => Vec::new(),
        }
    }
}

/// Puts words on clips, after `app.may(Permission::ChangeClips, "to ..")` in `setup`:
/// `clips::tag([clip.id], &["ace", "clutch"])`.
pub fn tag(clips: impl IntoIterator<Item = ClipId>, words: &[impl AsRef<str>]) {
    let clips = clips.into_iter().collect();
    let add = words.iter().map(|word| word.as_ref().to_owned()).collect();
    run::order(Op::Clips(ClipOp::Tag { clips, add, remove: Vec::new() }));
}

/// Takes words off clips.
pub fn untag(clips: impl IntoIterator<Item = ClipId>, words: &[impl AsRef<str>]) {
    let clips = clips.into_iter().collect();
    let remove = words.iter().map(|word| word.as_ref().to_owned()).collect();
    run::order(Op::Clips(ClipOp::Tag { clips, add: Vec::new(), remove }));
}

/// Keeps something about several clips at once, each with its own: one change of the library, not
/// one for every clip.
pub fn set_facts<F: Fact>(facts: impl IntoIterator<Item = (ClipId, F)>) {
    let op = facts_of(facts);
    if !matches!(&op, ClipOp::SetFacts { values, .. } if values.is_empty()) {
        run::order(Op::Clips(op));
    }
}

/// The change [`set_facts`] makes, for [`change`].
pub fn facts_of<F: Fact>(facts: impl IntoIterator<Item = (ClipId, F)>) -> ClipOp {
    let written = |(clip, fact)| Some((clip, run::written(F::NAME, &fact)?));
    let values = facts.into_iter().filter_map(written).collect();
    ClipOp::SetFacts { name: F::NAME.to_owned(), values }
}

/// Changes clips and waits for it, for whoever has more to do when one does not take it than let
/// the app say so. The others have their change then all the same.
pub async fn change(op: ClipOp) -> crate::Result {
    run::work_only(Op::Clips(op)).await
}

/// Moves clips to the bin, after the app asked the user.
pub async fn delete(clips: Vec<ClipId>) -> crate::Result {
    run::work_only(Op::Clips(ClipOp::Delete(clips))).await
}

/// What an add-on can do with a [`Clip`].
pub trait ClipExt {
    /// What this add-on knows about it as `F`.
    fn fact<F: Fact>(&self) -> Option<F>;
    /// What another add-on, by its id, knows about it; the type comes from a crate both use.
    fn fact_from<F: Fact>(&self, addon: &str) -> Option<F>;
    fn set_fact<F: Fact>(&self, fact: &F);
    fn forget_fact<F: Fact>(&self);
    fn tag(&self, word: &str);
    fn untag(&self, word: &str);
    fn has_tag(&self, word: &str) -> bool;
    fn rename(&self, title: impl Into<String>);
    fn set_favourite(&self, is_on: bool);
    fn set_picture(&self, picture: Picture);
    /// Its video, to send it: `http::post(url).file("file", clip.video())`.
    fn video(&self) -> File;
    /// Its picture, to show it.
    fn picture(&self) -> Picture;
    /// Its picture at a time.
    fn picture_at(&self, at: Span) -> Picture;
    /// When its last picture was taken.
    fn ends(&self) -> Time;
    /// What the game said of its session, by the game's own name for it: `clip.session("map")`.
    fn session(&self, name: &str) -> Option<&str>;
    /// Its moments of a kind, with those that count as it: a headshot is a `kill` too.
    fn moments_of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Moment>;
}

impl ClipExt for Clip {
    fn fact<F: Fact>(&self) -> Option<F> {
        self.fact_from(&crate::id())
    }

    fn fact_from<F: Fact>(&self, addon: &str) -> Option<F> {
        let name = format!("{addon}/{}", F::NAME);
        let read = decode(&self.facts.get(&name)?.0);
        read.inspect_err(|error| run::warn_once(&name, &format!("cannot be read: {error}"))).ok()
    }

    fn set_fact<F: Fact>(&self, fact: &F) {
        let Some(value) = run::written(F::NAME, fact) else { return };
        let (name, values) = (F::NAME.to_owned(), vec![(self.id, value)]);
        run::order(Op::Clips(ClipOp::SetFacts { name, values }));
    }

    fn forget_fact<F: Fact>(&self) {
        let (name, values) = (F::NAME.to_owned(), vec![(self.id, Blob::default())]);
        run::order(Op::Clips(ClipOp::SetFacts { name, values }));
    }

    fn tag(&self, word: &str) {
        tag([self.id], &[word]);
    }

    fn untag(&self, word: &str) {
        untag([self.id], &[word]);
    }

    fn has_tag(&self, word: &str) -> bool {
        self.tags.iter().any(|own| own.eq_ignore_ascii_case(word))
    }

    fn rename(&self, title: impl Into<String>) {
        run::order(Op::Clips(ClipOp::SetTitle { clip: self.id, title: title.into() }));
    }

    fn set_favourite(&self, is_on: bool) {
        run::order(Op::Clips(ClipOp::SetFavourite { clips: vec![self.id], is_on }));
    }

    fn set_picture(&self, picture: Picture) {
        run::order(Op::Clips(ClipOp::SetPicture { clip: self.id, picture }));
    }

    fn video(&self) -> File {
        Media::Clip(self.id).into()
    }

    fn picture(&self) -> Picture {
        Picture::Clip(self.id)
    }

    fn picture_at(&self, at: Span) -> Picture {
        Picture::ClipAt { clip: self.id, at }
    }

    fn ends(&self) -> Time {
        self.created + self.length
    }

    fn session(&self, name: &str) -> Option<&str> {
        self.session.get(name).map(String::as_str)
    }

    fn moments_of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Moment> {
        self.moments.iter().filter(move |moment| moment.is(kind))
    }
}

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

use backspin_contract::clip::{Clip, ClipId, Moment, Origin, Span, Time};
use backspin_contract::op::{Answer, ClipOp, Media, Op, Query, Question};
use backspin_contract::view::Picture;
use backspin_contract::{Blob, decode, encode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::run;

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

/// Looks for clips: `clips::find().game("cs2").favourites().all()`. The newest come first.
pub fn find() -> Find {
    Find(Query::default())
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

    pub fn since(mut self, time: Time) -> Self {
        self.0.from = Some(time);
        self
    }

    pub fn until(mut self, time: Time) -> Self {
        self.0.to = Some(time);
        self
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

/// What can be done with several clips at once.
pub fn tag(clips: impl IntoIterator<Item = ClipId>, words: &[&str]) {
    let clips = clips.into_iter().collect();
    let add = words.iter().map(|&word| word.to_owned()).collect();
    run::order(Op::Clips(ClipOp::Tag { clips, add, remove: Vec::new() }));
}

pub fn untag(clips: impl IntoIterator<Item = ClipId>, words: &[&str]) {
    let clips = clips.into_iter().collect();
    let remove = words.iter().map(|&word| word.to_owned()).collect();
    run::order(Op::Clips(ClipOp::Tag { clips, add: Vec::new(), remove }));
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
    fn video(&self) -> Media;
    /// Its picture, to show it.
    fn picture(&self) -> Picture;
    /// Its picture at a time.
    fn picture_at(&self, at: Span) -> Picture;
    /// When its first picture was played; for a video made from other clips, when it was made.
    fn starts(&self) -> Time;
    /// When its last picture was played.
    fn ends(&self) -> Time;
    /// Its moments of a kind.
    fn moments_of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Moment>;
}

impl ClipExt for Clip {
    fn fact<F: Fact>(&self) -> Option<F> {
        self.fact_from(&crate::id())
    }

    fn fact_from<F: Fact>(&self, addon: &str) -> Option<F> {
        let fact = self.facts.get(&format!("{addon}/{}", F::NAME))?;
        decode(&fact.0).ok()
    }

    fn set_fact<F: Fact>(&self, fact: &F) {
        let (name, value) = (F::NAME.to_owned(), Blob(encode(fact)));
        run::order(Op::Clips(ClipOp::SetFact { clip: self.id, name, value }));
    }

    fn forget_fact<F: Fact>(&self) {
        let (name, value) = (F::NAME.to_owned(), Blob::default());
        run::order(Op::Clips(ClipOp::SetFact { clip: self.id, name, value }));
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

    fn video(&self) -> Media {
        Media::Clip(self.id)
    }

    fn picture(&self) -> Picture {
        Picture::Clip(self.id)
    }

    fn picture_at(&self, at: Span) -> Picture {
        Picture::ClipAt(self.id, at)
    }

    fn starts(&self) -> Time {
        match self.origin {
            Origin::Recording | Origin::Export => self.created,
            Origin::Hotkey | Origin::Auto => self.created - self.length,
        }
    }

    fn ends(&self) -> Time {
        self.starts() + self.length
    }

    fn moments_of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Moment> {
        self.moments.iter().filter(move |moment| moment.kind == kind)
    }
}

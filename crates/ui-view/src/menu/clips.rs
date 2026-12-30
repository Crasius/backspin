//! What add-ons have in a menu about clips, wherever the app opens one: over the wall, on a heading
//! or under the Export of the player. Whoever opens it says which clips it is about and what it knows
//! of them ([`Clips`]); the rest is the same everywhere.
//!
//! - A menu holds the entries for the game of its clips and those for every game; on several clips only
//!   those that fit all of them, in their words for several, and none that takes one clip alone.
//!   An entry that needs the video or a track of sound rests, with the reason, where a clip has
//!   none, and one that changes the clip while a change of it is being saved: the app knows that
//!   without asking.
//! - An entry whose add-on decides per clip ([`Does::Asks`]) is asked for before the menu opens
//!   ([`ask`]), as the pointer comes to what opens it, so its entries are there when it does. Until
//!   the answer it stands there resting under its own name. One for a single clip is asked about the
//!   clip whose menu it is, also in the menu of several.
//! - **What is alike stands together**, by the groups the entries name
//!   ([`backspin_contract::group`]), whichever add-on they are from. [`Stood`] merges them as the
//!   menu opens and keeps that until it closes ([`super`]); whose menu it is says where each group
//!   stands ([`Stood::take`]).
//! - What an entry opens stands at what it was picked on ([`Places::picked_at`]).

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::group::{Group, Known};
use backspin_contract::link::About;
use backspin_contract::op::Track;
use backspin_contract::place::{Content, Contribution, Does, Place, counted};
use backspin_contract::view::MenuEntry;
use bsp_groups::{Here, Merged, Own, Row};
use bsp_i18n::{Text, text};
use egui::{Id, Rect, Ui};

use super::{Choice, Held, Line, Rests, Waits, Whose};
use crate::places::Answer;
use crate::{Added, Places};

/// Why an entry rests that needs the video, on one clip and on several.
pub const NOT_HERE: Text = text!("menu.why.not_here");
pub const NOT_ALL_HERE: Text = text!("menu.why.not_all_here");
/// Why one rests that changes the clips, while a change of one of several is being saved. On one
/// clip it rests without a word, as the app's own entries do.
pub const SAVING: Text = text!("menu.why.saving");
/// Why one rests that needs a track of sound the clips do not have.
const NO_TRACK: Text = text!("menu.why.no_track");

/// The clips a menu is about, and what the app knows of them together, which an entry can rest for.
#[derive(Clone, Debug, Default)]
pub struct Clips {
    pub ids: Vec<ClipId>,
    /// The video of each is on this PC.
    pub is_here: bool,
    /// The tracks of sound each of them has.
    pub tracks: Vec<Track>,
    /// A change of one of them is being saved.
    pub is_saving: bool,
}

impl Clips {
    pub fn about(&self) -> About {
        About::Clips(self.ids.clone())
    }

    /// Whether `own` rests on these clips, and why, as far as the app knows it without asking. Its
    /// line, its button and its key all go by this, as they are drawn and once more as the user
    /// picks them ([`choose`]).
    pub fn rests(&self, own: &Contribution) -> Rests {
        match self.why(own) {
            Some(why) => Rests::Because(why.get().to_owned()),
            None if !(own.changes_clip && self.is_saving) => Rests::No,
            None if self.ids.len() > 1 => Rests::Because(SAVING.get().to_owned()),
            None => Rests::Silent,
        }
    }

    /// What `own` needs that these clips do not have.
    fn why(&self, own: &Contribution) -> Option<Text> {
        if own.needs_video && !self.is_here {
            return Some(if self.ids.len() > 1 { NOT_ALL_HERE } else { NOT_HERE });
        }
        // One this version does not know is none it could say is there.
        let track = own.needs_track?;
        (track == Track::Newer || !self.tracks.contains(&track)).then_some(NO_TRACK)
    }
}

/// Whose menu it is, and of which clips.
pub struct Target<'a> {
    pub places: &'a Places,
    pub place: Place,
    pub clips: Cow<'a, Clips>,
    /// The one of several clips whose menu it is: an entry for a single clip is asked about it.
    pub at: Option<Clips>,
    /// The game all of them are of; none where they are of several.
    pub game: Option<&'a str>,
}

impl Target<'_> {
    /// The clips `own` is about: one for a single clip that is asked is about the clip whose menu it
    /// is. None where it does not stand in the menu of these clips.
    pub fn clips_of(&self, own: &Contribution) -> Option<&Clips> {
        if self.clips.ids.len() <= 1 || !own.one_clip {
            return Some(&self.clips);
        }
        self.at.as_ref().filter(|_| own.does == Does::Asks)
    }

    /// Who fills this place for these clips.
    pub fn added(&self) -> Vec<Rc<Added>> {
        self.places.at(&self.place, self.game)
    }

    /// Whether `own` can be done to all of these clips, as far as the app knows it.
    pub fn can(&self, own: &Contribution) -> bool {
        self.clips_of(own).is_some_and(|clips| clips.rests(own) == Rests::No)
    }

    /// The line of `added` on all of these clips.
    pub fn runs<P: From<Choice>>(&self, added: &Added) -> Line<P> {
        runs(added, &self.clips)
    }

    /// What a pick of `added` on all of these clips stands for.
    pub fn choice(&self, added: &Added) -> Choice {
        choice(added, &self.clips)
    }

    /// What the add-ons have for this place, and the views it is from. One that has nothing for
    /// these clips still counts for whether another stands alone in its group.
    fn parts<P: From<Choice> + Clone>(&self) -> (Vec<Part<P>>, Vec<Asked>) {
        let (mut parts, mut asked) = (Vec::new(), Vec::new());
        let here = self.added();
        for added in self.places.at_every_game(&self.place) {
            let own = &added.contribution;
            let part = |group: Option<&Group>, line| Part {
                addon: added.addon.clone(),
                name: added.addon_name.clone(),
                group: group.cloned(),
                line,
            };
            let nothing = part(own.group.as_ref(), None);
            let clips = self.clips_of(own).filter(|_| here.iter().any(|at| Rc::ptr_eq(at, &added)));
            let Some(clips) = clips else {
                parts.push(nothing);
                continue;
            };
            if own.does != Does::Asks || clips.why(own).is_some() {
                parts.push(part(own.group.as_ref(), Some(runs(&added, clips))));
                continue;
            }
            let whose = added.whose(clips.about());
            let answer = self.places.answer_of(&whose);
            let (group, key) = (own.group.clone(), own.key.clone());
            asked.push(Asked { whose: whose.clone(), group, key });
            let Some((content, answer)) = answer else {
                let waits = Some(Waits::View(whose));
                let line = Line { rests: Rests::Silent, waits, ..line(own, clips) };
                parts.push(part(own.group.as_ref(), Some(line)));
                continue;
            };
            let count = parts.len();
            let entries = entries(&content, own.key.as_deref());
            for (group, entry) in super::grouped(&entries, own.group.as_ref()) {
                let line = super::line(entry, &picks(&whose, answer));
                parts.extend((!line.is_separator()).then(|| part(group, Some(line))));
            }
            if parts.len() == count {
                parts.push(nothing);
            }
        }
        (parts, asked)
    }
}

/// What a pick of `added` on `clips` stands for.
fn choice(added: &Added, clips: &Clips) -> Choice {
    Choice { whose: added.whose(clips.about()), entry: None }
}

/// The line of an entry that runs, on `clips`.
fn runs<P: From<Choice>>(added: &Added, clips: &Clips) -> Line<P> {
    Line { pick: Some(choice(added, clips).into()), ..line(&added.contribution, clips) }
}

/// The line of `own` on `clips`, which nothing can pick yet.
fn line<P>(own: &Contribution, clips: &Clips) -> Line<P> {
    let count = clips.ids.len();
    let words = own.title_of_many.as_str();
    let many = (count > 1 && !words.is_empty()).then(|| counted(words, count));
    // Under the word of a group it is called by its title, also on several clips.
    let (label, alone) = if own.alone.is_empty() {
        (many.unwrap_or_else(|| own.title.clone()), String::new())
    } else {
        (own.title.clone(), many.unwrap_or_else(|| own.alone.clone()))
    };
    let key = own.key.clone().unwrap_or_default();
    Line { label, alone, key, rests: clips.rests(own), ..Line::default() }
}

/// The entries in `content`. The `key` of the contribution is that of the first one that does
/// something, unless that has its own.
pub fn entries<'c>(content: &'c Content, key: Option<&str>) -> Cow<'c, [MenuEntry]> {
    let Content::Menu(entries) = content else { return Cow::Borrowed(&[]) };
    let first = entries.iter().position(|entry| entry.action.is_some());
    match (key, first) {
        (Some(key), Some(first)) if entries[first].key.is_empty() => {
            let mut entries = entries.clone();
            key.clone_into(&mut entries[first].key);
            Cow::Owned(entries)
        }
        _ => Cow::Borrowed(entries),
    }
}

/// What a pick of an action in `answer` asks for.
fn picks<P: From<Choice>>(whose: &Whose, answer: Answer) -> impl Fn(u32) -> P {
    let whose = whose.clone();
    move |action| Choice { whose: whose.clone(), entry: Some((answer, action)) }.into()
}

/// What an add-on has for a group of a menu, or that it has nothing there now.
#[derive(Clone, Debug)]
pub struct Part<P> {
    pub addon: String,
    pub name: String,
    pub group: Option<Group>,
    pub line: Option<Line<P>>,
}

impl<P> Part<P> {
    /// `addon` is there, and has something elsewhere in the menu.
    const fn nothing(addon: String) -> Self {
        Self { addon, name: String::new(), group: None, line: None }
    }
}

/// A view entries of a menu are from, with the group and the key of its contribution.
#[derive(Clone, Debug)]
struct Asked {
    whose: Whose,
    group: Option<Group>,
    key: Option<String>,
}

/// What stands in a menu since it opened, of whoever.
#[derive(Clone, Debug)]
pub struct Stood<P> {
    merged: Merged<Line<P>>,
    /// What is in no group: the other entries of the storages for a clip, a heading's own.
    pub own: Vec<Line<P>>,
    /// They are asked for while it is open, so that a pick in one still finds what it means.
    asked: Vec<Asked>,
    waiting: Vec<Waits>,
    /// It was one line that only opened others, so those stand in it: whose menu it is says so.
    pub is_opened: bool,
}

/// The rows that came for a line, by where that stands.
type Came<'a, P> = Box<dyn Fn(&mut Here<'_>) -> Vec<Row<Line<P>>> + 'a>;

impl<P: From<Choice> + Clone> Stood<P> {
    /// What the add-ons have for `target`, with the `others` that come from elsewhere and their `own`
    /// lines, each with its add-on.
    pub fn of(
        target: Option<&Target<'_>>,
        others: Vec<Part<P>>,
        own: Vec<(String, Line<P>)>,
    ) -> Self {
        let (mut parts, asked) = target.map(Target::parts).unwrap_or_default();
        parts.extend(others);
        // They have their part of the menu too.
        let nothing = |(addon, _): &(String, _)| Part::nothing(addon.clone());
        parts.extend(own.iter().map(nothing));
        let mut merged = super::merged(parts.iter().map(|part| Own {
            addon: &part.addon,
            addon_name: &part.name,
            // `Places` has an add-on's entries in their order.
            order: 0,
            group: part.group.as_ref(),
            can_stand_alone: part.line.as_ref().is_some_and(|line| !line.alone.is_empty()),
            size: part.line.as_ref().map(Line::size).unwrap_or_default(),
            levels: part.line.as_ref().map_or(0, Line::levels),
            what: part.line.clone(),
        }));
        let own = own.into_iter().flat_map(|(addon, line)| {
            super::stand(super::came(&addon, [(None, line)], &mut merged.at_the_root()))
        });
        let own: Vec<_> = own.collect();
        let lines = parts.iter().filter_map(|part| part.line.as_ref()).chain(&own);
        let waiting = lines.filter_map(|line| line.waits.clone()).collect();
        Self { merged, own, asked, waiting, is_opened: false }
    }

    /// Lines of its own are from the view `whose`, which is asked for as long as it is open.
    pub fn asks(&mut self, whose: Whose) {
        self.asked.push(Asked { whose, group: None, key: None });
    }

    /// The menu has a line of its own that opens what is in `known`.
    pub fn has_word(&mut self, known: Known) {
        self.merged.has_word(known);
    }

    /// Takes the answers that came since the menu of `held` opened: `stored` says those of a
    /// storage, with its add-on.
    pub fn renew(
        held: &mut Held<Self>,
        (ui, places): (&Ui, Option<&Places>),
        stored: impl Fn(&Waits) -> Option<(String, Vec<Line<P>>)>,
    ) where
        P: Send + Sync + 'static,
    {
        let was = Arc::clone(&held.what);
        let mut came: Vec<(Waits, Came<'_, P>)> = Vec::new();
        for Asked { whose, group, key } in &was.asked {
            let answer = places.and_then(|own| own.answer_of(whose));
            let waits = Waits::View(whose.clone());
            if let Some((content, answer)) = answer.filter(|_| was.waiting.contains(&waits)) {
                let rows = move |here: &mut Here<'_>| {
                    let (own, to) = ((&*whose.addon, group.as_ref()), picks(whose, answer));
                    super::answer(&entries(&content, key.as_deref()), own, here, &to)
                };
                came.push((waits, Box::new(rows)));
            }
        }
        for waits in &was.waiting {
            let rows = stored(waits).map(|(addon, lines)| -> Came<'_, P> {
                Box::new(move |here| {
                    let all = lines.iter().map(|line| (None, line.clone()));
                    super::came(&addon, all, here)
                })
            });
            came.extend(rows.map(|rows| (waits.clone(), rows)));
        }
        if came.is_empty() {
            return;
        }
        let answers = |line: &mut Line<P>, here: &mut Here<'_>| {
            let answer = came.iter().find(|(of, _)| Some(of) == line.waits.as_ref());
            if let Some((_, rows)) = answer {
                line.answered(rows(here));
            }
        };
        held.change(ui, |own| {
            own.waiting.retain(|waits| !came.iter().any(|(of, _)| of == waits));
            own.merged.each_mut(&mut |line, here| answers(line, here));
            for line in &mut own.own {
                answers(line, &mut own.merged.at_the_root());
            }
        });
    }

    /// The lines of `known`, which has a place of its own in this menu.
    pub fn take(&mut self, known: Known) -> Vec<Line<P>> {
        plain(super::stand(self.merged.take(known)))
    }

    /// All others.
    pub fn rest(self) -> Vec<Line<P>> {
        plain(super::stand(self.merged.rest()))
    }
}

/// `lines` without icons: in a menu about clips no entry of the app has one either.
fn plain<P>(lines: Vec<Line<P>>) -> Vec<Line<P>> {
    let line = |line: Line<P>| Line { icon: None, beside: plain(line.beside), ..line };
    lines.into_iter().map(line).collect()
}

/// Asks the add-ons that decide per clip, before the menu of `target` opens (module doc).
pub fn ask(target: &Target<'_>) {
    each_asked(target, |added, about| target.places.show(added, about));
}

/// The same while it is closed, for the keys of their entries ([`Places::ahead`]).
pub fn ask_for_keys(target: &Target<'_>) {
    each_asked(target, |added, about| target.places.ahead(added, about));
}

fn each_asked<R>(target: &Target<'_>, ask: impl Fn(&Added, About) -> R) {
    for added in target.added() {
        let own = &added.contribution;
        if let Some(clips) = target.clips_of(own).filter(|_| own.does == Does::Asks) {
            ask(&added, clips.about());
        }
    }
}

/// Does what the user picked at `owner`, which gets the focus back when what opens there closes.
/// `clips` are those the choice is about as they are now: what a line of its kind rests for can have
/// come since it was drawn, and then nothing is done either.
pub fn choose(places: &Places, clips: &Clips, choice: &Choice, (at, from): (Rect, Option<Id>)) {
    let whose = &choice.whose;
    let rests = |own: Rc<Added>| clips.rests(&own.contribution) != Rests::No;
    if !clips.ids.is_empty() && places.named(whose).is_some_and(rests) {
        places.says_gone(&whose.addon);
    } else {
        places.choose(choice);
    }
    places.picked_at(at, from);
}

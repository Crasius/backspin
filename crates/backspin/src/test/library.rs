//! What the add-on's questions are answered from: the clips, the settings, all the app knows.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId, Described, MomentKind, Origin, Span, Time};
use backspin_contract::message::GameRun;
use backspin_contract::op::{
    Answer, Fault, FaultKind, HttpRequest, Query, Question, Samples, Track, Words, host_of,
    origin_of,
};
use backspin_contract::package::{
    Entered, Fit, Other, Permission, SettingValue, SettingValues, Setup, missing_for, reaches,
};
use backspin_contract::place::{Wall, WallFilter};
use backspin_contract::storage::{Plays, StorageState};
use backspin_contract::view::Guest;
use backspin_contract::{Blob, decode};

use crate::input;
use crate::input::Input;
use crate::run::{self};

/// What all add-ons of an app share.
#[derive(Default)]
pub(super) struct World {
    pub(super) now: Cell<Time>,
    pub(super) offset: Cell<i32>,
    pub(super) clips: RefCell<Vec<Clip>>,
    /// What the test said the clips are described by.
    pub(super) described: RefCell<Described>,
    /// How often clips changed.
    pub(super) changes: Cell<u64>,
    /// How many videos were made.
    made: Cell<u128>,
    pub(super) running: RefCell<Vec<GameRun>>,
    /// Empty for English.
    pub(super) language: RefCell<String>,
    /// The interfaces the add-ons in it provide.
    pub(super) provided: RefCell<BTreeSet<String>>,
    /// Those add-ons, by their ids.
    pub(super) addons: RefCell<BTreeSet<String>>,
}

/// What the add-on's questions are answered from.
#[derive(Clone, Default)]
pub(super) struct Library {
    pub(super) world: Rc<World>,
    pub(super) settings: RefCell<BTreeMap<Option<String>, Blob>>,
    pub(super) saved: RefCell<BTreeMap<String, Blob>>,
    /// What the test says stands in each; nothing for one the add-on only asked for.
    pub(super) secrets: RefCell<BTreeMap<String, Option<String>>>,
    /// Where the addresses lead that the user entered, as the app notes them.
    pub(super) entered: RefCell<Entered>,
    /// Tracks of clips, and what is written for a copy.
    pub(super) sounds: RefCell<Vec<(ClipId, Track, Vec<f32>)>>,
    pub(super) written: RefCell<Vec<f32>>,
    /// What the game says now (`recorder::now`).
    pub(super) said: RefCell<BTreeMap<String, Blob>>,
    /// The mouse and the keys of clips, whole.
    pub(super) inputs: RefCell<BTreeMap<ClipId, (input::About, Input)>>,
    /// By folder and path.
    pub(super) files: RefCell<BTreeMap<(String, String), Vec<u8>>>,
    /// How its storage does.
    pub(super) storage: RefCell<Option<Box<StorageState>>>,
    /// What links to its clips play.
    pub(super) plays: RefCell<BTreeMap<ClipId, Plays>>,
    /// Who stands in its regions and in the areas it replaces.
    pub(super) guests: RefCell<BTreeMap<String, Vec<Guest>>>,
    /// The other add-ons `setup` names, and the versions of those that are there; `None` for one that
    /// went.
    pub(super) others: RefCell<Vec<Other>>,
    pub(super) versions: RefCell<BTreeMap<String, Option<String>>>,
    /// What `setup` asks for.
    pub(super) may: RefCell<Vec<Permission>>,
    /// The clips of every wall the test showed, the first one with the number 1.
    pub(super) walls: RefCell<Vec<Vec<ClipId>>>,
    /// Whether the add-on heard or saw something of the user (`Op::needs`).
    pub(super) knows_user: Cell<bool>,
}

impl Library {
    /// The add-on `id` is in the app, and what its `setup` needs with it.
    pub(super) fn takes_in(&self, id: &str, setup: &Setup) {
        self.world.addons.borrow_mut().insert(id.to_owned());
        let mut versions = self.versions.borrow_mut();
        for own in &setup.needs_addons {
            versions.entry(own.addon.clone()).or_insert_with(|| Some(own.from.clone()));
        }
        self.others.replace(setup.others().cloned().collect());
    }

    /// Whether the add-on `id` works in the app, in a version this one was made for.
    pub(super) fn has(&self, id: &str) -> bool {
        let others = self.others.borrow();
        let Some(other) = others.iter().find(|own: &&Other| own.addon == id) else { return false };
        match self.versions.borrow().get(id) {
            Some(version) => version.as_ref().is_some_and(|own| other.fits(own) == Fit::Yes),
            None => self.world.addons.borrow().contains(id),
        }
    }

    /// The user, or a service they signed in to, has given a secret this value.
    pub(super) fn give_secret(&self, name: &str, value: Option<&str>) {
        let origin = value.and_then(|own| origin_of(own.trim()));
        note(&mut self.entered.borrow_mut(), name, origin);
        self.secrets.borrow_mut().insert(name.to_owned(), value.map(str::to_owned));
    }

    /// Notes where the texts lead that the user changed; those of the add-on lead nowhere.
    pub(super) fn note_texts(&self, next: &Blob, is_user: bool) {
        let read = |own: &Blob| decode::<SettingValues>(&own.0).unwrap_or_default();
        let now = self.settings.borrow().get(&None).map_or_default(read);
        for (key, value) in read(next) {
            let SettingValue::Text(text) = &value else { continue };
            if now.get(&key) != Some(&value) && !self.secrets.borrow().contains_key(&key) {
                let origin = origin_of(text.trim()).filter(|_| is_user);
                note(&mut self.entered.borrow_mut(), &key, origin);
            }
        }
    }

    /// Whether the app would send the request where it leads once its secrets are in it, by the
    /// permissions the add-on asks for.
    pub(super) fn may_reach(&self, request: &HttpRequest) -> Result<(), Fault> {
        let refused = |kind, text| Err(Fault { kind, text });
        let mut url = request.url.clone();
        for name in &request.secrets {
            match self.secrets.borrow().get(name) {
                None => return refused(FaultKind::NotSetUp, format!("`{name}` is not set yet")),
                Some(Some(value)) => url = url.replace(&format!("{{{name}}}"), value.trim()),
                Some(None) if url.contains(&format!("{{{name}}}")) => {
                    let text = format!(
                        "the test does not say what the user entered as `{name}`: \
                         `app.secret(\"{name}\", \"https://..\")`"
                    );
                    return refused(FaultKind::NotSetUp, text);
                }
                Some(None) => {}
            }
        }
        let entered = self.entered.borrow();
        if reaches(&self.may.borrow(), &entered, &url) {
            if let Some(host) = plain_host(&url).filter(|host| !is_at_home(host)) {
                let text = format!(
                    "`{host}` is not at home, and `http://` leads only there and to this PC: \
                     everywhere else it is `https://`"
                );
                return refused(FaultKind::NotAllowed, text);
            }
            return Ok(());
        }
        refused(FaultKind::NotAllowed, missing_for(&entered, &url))
    }

    /// The place a request goes to: its address, and the secrets in it.
    pub(super) fn destination(&self, request: &HttpRequest) -> String {
        let address = request.url.split('?').next().unwrap_or_default();
        let secrets = self.secrets.borrow();
        let given: Vec<_> = request.secrets.iter().map(|name| secrets.get(name)).collect();
        format!("{address} {given:?}")
    }

    pub(super) fn in_a_new_world() -> Self {
        let own = Self::default();
        own.world.now.set(Time(1_700_000_000_000));
        own
    }

    pub(super) fn answer(&self, question: Question) -> Answer {
        if let Some(lacks) = question.needs().filter(|own| !self.may.borrow().contains(own)) {
            let text = format!("was not answered: {}", lacks.missing());
            run::warn_once(&backspin_contract::name_of(&question), &text);
            return question.unanswered();
        }
        if question.needs().is_some_and(|own| own.tells_of_user()) {
            self.knows_user.set(true);
        }
        match question {
            Question::Now => Answer::Now(self.world.now.get()),
            Question::Offset(_) => Answer::Offset(self.world.offset.get()),
            Question::Clip(id) => {
                let clips = self.world.clips.borrow();
                Answer::Clip(clips.iter().find(|clip| clip.id == id).cloned().map(Box::new))
            }
            Question::Clips(query) => Answer::Clips(self.find(&query)),
            Question::Settings { game } => {
                let settings = self.settings.borrow();
                Answer::Settings(settings.get(&game).or_else(|| settings.get(&None)).cloned())
            }
            Question::Saved(name) => Answer::Saved(self.saved.borrow().get(&name).cloned()),
            Question::HasSecret(name) => {
                Answer::HasSecret(self.secrets.borrow().contains_key(&name))
            }
            Question::Running => Answer::Running(self.world.running.borrow().clone()),
            Question::Words => {
                let language = self.world.language.borrow().clone();
                // The messages are read where they are written (`backspin::words`).
                let words = Words { language, ..Words::default() };
                Answer::Words((!words.language.is_empty()).then(|| Box::new(words)))
            }
            Question::Storage => Answer::Storage(self.storage.borrow().clone()),
            Question::Plays { clip, .. } => {
                Answer::Plays(self.plays.borrow().get(&clip).cloned().map(Box::new))
            }
            Question::Described => Answer::Described(Box::new(self.described())),
            Question::OnWall { wall, first, count } => {
                Answer::OnWall(self.on_wall(wall, first as usize, count as usize))
            }
            Question::Guests(name) => {
                Answer::Guests(self.guests.borrow().get(&name).cloned().unwrap_or_default())
            }
            Question::Has(id) => Answer::Has(self.has(&id)),
            Question::AboutInput(clip) => {
                let inputs = self.inputs.borrow();
                Answer::AboutInput(inputs.get(&clip).map(|(about, _)| Box::new(about.clone())))
            }
            Question::Input { clip, from, to } => {
                let inputs = self.inputs.borrow();
                Answer::Input(inputs.get(&clip).map(|(_, all)| Box::new(part_of(all, from, to))))
            }
        }
    }

    /// What the test said the clips are described by, then the kinds of their moments under the
    /// words those have themselves.
    fn described(&self) -> Described {
        let mut own = self.world.described.borrow().clone();
        for moment in self.find(&Query::default()).into_iter().flat_map(|clip| clip.moments) {
            if own.kinds.iter().any(|kind| kind.id == moment.kind) {
                continue;
            }
            let (one, many) = (moment.label.clone(), moment.label);
            own.kinds.push(MomentKind { id: moment.kind, one, many, is_sum: moment.count > 0 });
        }
        own
    }

    /// A wall with these clips, narrowed so.
    pub(super) fn wall(&self, filter: WallFilter, clips: Vec<ClipId>) -> Wall {
        let number = |own: usize| u32::try_from(own).unwrap_or(u32::MAX);
        let (count, all) = (number(clips.len()), number(self.world.clips.borrow().len()));
        let mut walls = self.walls.borrow_mut();
        walls.push(clips);
        Wall { id: walls.len() as u64, filter, count, all }
    }

    fn on_wall(&self, wall: u64, first: usize, count: usize) -> Vec<Option<Clip>> {
        let walls = self.walls.borrow();
        let own = usize::try_from(wall).ok().and_then(|own| walls.get(own.checked_sub(1)?));
        let ids = own.into_iter().flatten().skip(first).take(count);
        let clips = self.world.clips.borrow();
        ids.map(|id| clips.iter().find(|clip| clip.id == *id).cloned()).collect()
    }

    pub(super) fn find(&self, query: &Query) -> Vec<Clip> {
        let has_fact = |clip: &Clip, name: &str| {
            clip.facts.keys().any(|key| key == name || key.rsplit('/').next() == Some(name))
        };
        let fits = |clip: &&Clip| {
            query.game.as_ref().is_none_or(|game| clip.game == *game)
                && query.from.is_none_or(|from| clip.created >= from)
                && query.to.is_none_or(|to| clip.created <= to)
                && query.tag.as_ref().is_none_or(|tag| clip.tags.contains(tag))
                && (!query.only_favourites || clip.favourite)
                && query.fact.as_ref().is_none_or(|fact| has_fact(clip, fact))
        };
        let mut clips: Vec<Clip> = self.world.clips.borrow().iter().filter(fits).cloned().collect();
        clips.sort_by_key(|clip| std::cmp::Reverse((clip.created, clip.id)));
        clips.truncate(query.limit.map_or(usize::MAX, |limit| limit as usize));
        clips
    }

    pub(super) fn change(&self, ids: &[ClipId], change: impl Fn(&mut Clip)) {
        let mut clips = self.world.clips.borrow_mut();
        clips.iter_mut().filter(|clip| ids.contains(&clip.id)).for_each(change);
        self.world.changed();
    }

    /// A stretch of a track, filled up with nothing behind its end.
    pub(super) fn sound(&self, clip: ClipId, track: Track, from: u64, count: u32) -> Samples {
        let sounds = self.sounds.borrow();
        let own = sounds.iter().find(|(id, own, _)| *id == clip && *own == track);
        let whole = own.map_or(&[][..], |(_, _, whole)| whole);
        let from = usize::try_from(from).unwrap_or(usize::MAX);
        let part = whole.iter().skip(from).take(count as usize);
        let data = Blob(part.flat_map(|sample| sample.to_le_bytes()).collect());
        Samples { data, total: whole.len() as u64 }
    }

    pub(super) fn write_sound(&self, from: u64, samples: &Samples) {
        let (new, _) = samples.data.0.as_chunks::<4>();
        let from = usize::try_from(from).unwrap_or_default();
        let mut written = self.written.borrow_mut();
        let len = written.len().max(from + new.len());
        written.resize(len, 0.0);
        for (own, new) in written.iter_mut().skip(from).zip(new) {
            *own = f32::from_le_bytes(*new);
        }
    }
}

impl World {
    pub(super) fn changed(&self) {
        self.changes.set(self.changes.get() + 1);
    }

    /// Puts a video into the library that was made from others.
    pub(super) fn make(&self, clip: Clip) -> ClipId {
        let id = ClipId(u128::MAX - self.made.get());
        self.made.set(self.made.get() + 1);
        let (created, origin) = (self.now.get(), Origin::Export);
        self.clips.borrow_mut().push(Clip { id, created, origin, is_here: true, ..clip });
        self.changed();
        id
    }
}

/// The host of an address that is not encrypted.
fn plain_host(url: &str) -> Option<String> {
    origin_of(url).filter(|own| own.starts_with("http:")).and_then(|_| host_of(url))
}

/// Whether a host is one of the user's own, as far as its name says so: Backspin itself looks where the name
/// leads.
fn is_at_home(host: &str) -> bool {
    const ENDS: [&str; 6] = [".local", ".lan", ".home", ".internal", ".home.arpa", ".fritz.box"];
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(own)) => own.is_loopback() || own.is_private(),
        Ok(IpAddr::V6(own)) => own.is_loopback() || own.is_unique_local(),
        Err(_) => !host.contains('.') || ENDS.iter().any(|end| host.ends_with(end)),
    }
}

/// The stretch from `from` to before `to` of `all`, with what is true at its start.
pub(super) fn part_of(all: &Input, from: Span, to: Span) -> Input {
    let mut start = all.start.clone();
    for moved in all.mouse.iter().filter(|own| i64::from(own.at) < from.0) {
        start.mouse[0] += i64::from(moved.x);
        start.mouse[1] += i64::from(moved.y);
        start.buttons = moved.buttons;
    }
    for own in all.keys.iter().filter(|own| i64::from(own.at) < from.0) {
        start.down.retain(|key| *key != own.key);
        match own.press {
            input::Press::Up => {}
            input::Press::Down => start.down.push(own.key),
            input::Press::Hidden => start.is_hidden = true,
            input::Press::Shown => start.is_hidden = false,
        }
    }
    for own in all.depth.iter().filter(|own| i64::from(own.at) < from.0) {
        if own.key == input::Depth::LIVE {
            start.is_deep = own.depth != 0;
            continue;
        }
        start.depth.retain(|(key, _)| *key != own.key);
        if own.depth != 0 {
            start.depth.push((own.key, own.depth));
        }
    }
    let is_in = |at: i32| (from.0..to.0).contains(&i64::from(at));
    Input {
        from,
        to,
        start,
        mouse: all.mouse.iter().filter(|own| is_in(own.at)).copied().collect(),
        keys: all.keys.iter().filter(|own| is_in(own.at)).copied().collect(),
        depth: all.depth.iter().filter(|own| is_in(own.at)).copied().collect(),
    }
}

/// An empty value takes the old one away, as everywhere in the contract.
pub(super) fn put(all: &mut BTreeMap<String, Blob>, name: &str, value: &Blob) {
    if value.0.is_empty() {
        all.remove(name);
    } else {
        all.insert(name.to_owned(), value.clone());
    }
}

/// Notes where an address the user entered leads, or that none stands there.
pub(super) fn note(entered: &mut Entered, name: &str, origin: Option<String>) {
    match origin {
        Some(origin) => entered.insert(name.to_owned(), origin),
        None => entered.remove(name),
    };
}

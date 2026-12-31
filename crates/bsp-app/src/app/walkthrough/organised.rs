//! The app with the add-ons it ships for a clip at work (`bsp_addon_stage`): the one for collections
//! and tags, the two that draw the mouse and the keys over it and the one for the user's own pictures,
//! themselves, at the other end of the app's line to the host.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs;
use std::os::windows::fs::OpenOptionsExt as _;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip::Time;
use backspin_contract::link::{AddonState, FromHost, ToHost, Whose};
use backspin_contract::message::ViewId;
use bsp_addon_stage::Stage;
use bsp_model::collection::CollectionId;
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::{AppPaths, library};
use egui::Key;
use egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_view::Link;

use super::file::{Collection, Collections};
use super::{Clip, World};
use crate::app::App;
use crate::app::host::line::{Line, State, kept};
use crate::app::host::{HostParts, Wake};

const ORGANISE: &str = "organise";

/// The add-ons a host lists beside the one that works here, for a test that plays them.
pub type Beside = Rc<RefCell<Vec<AddonState>>>;

/// The stage as the app's line: its answers wait for a frame, so each asks for one.
struct Staged {
    stage: Stage,
    beside: Beside,
    wake: Wake,
}

impl Link for Staged {
    fn send(&self, message: ToHost) {
        self.stage.send(message);
        if self.stage.is_waiting() {
            (self.wake)();
        }
    }

    fn receive(&self) -> Option<FromHost> {
        let mut said = self.stage.receive()?;
        if let FromHost::Addons(addons) = &mut said {
            addons.extend(self.beside.borrow().iter().cloned());
        }
        Some(said)
    }
}

impl Line for Staged {
    fn state(&self) -> State {
        State::Up(1)
    }

    fn start(&self) {}

    fn rest(&self) {}
}

/// The host of an app on `paths` at `now`, with the add-ons on and those `beside` them. It reads the
/// clips when the app starts, so what a test wrote until then is there.
pub fn host(paths: AppPaths, now: WallTime, beside: Beside) -> HostParts {
    let overlays = |stage: Stage| {
        stage
            .with::<mouse_overlay::MouseOverlay>("mouse-overlay", "Mouse", "mouse")
            .with::<keyboard_overlay::KeyboardOverlay>("keyboard-overlay", "Keys", "keyboard")
            .with::<beside::Beside>("beside", "Pictures", "image")
    };
    host_with(paths, now, beside, overlays)
}

/// [`host`] with the add-on for collections and tags and those `more` puts on the stage.
pub fn host_with(
    paths: AppPaths,
    now: WallTime,
    beside: Beside,
    more: impl FnOnce(Stage) -> Stage + 'static,
) -> HostParts {
    let line = move |wake| -> Box<dyn Line> { line_of(more(filed(paths, now)), beside, wake) };
    HostParts {
        line: Box::new(line),
        kept: Box::new(kept::Nothing),
        starts: true,
        programs: None,
        setup: None,
    }
}

/// The app's line to the add-ons on `stage`, which lists those `beside` them too.
pub fn line_of(stage: Stage, beside: Beside, wake: Wake) -> Box<dyn Line> {
    Box::new(Staged { stage, beside, wake })
}

/// The add-on for collections and tags alone.
fn filed(paths: AppPaths, now: WallTime) -> Stage {
    let stage = Stage::new(paths, Time(now.as_unix_millis()));
    stage.with::<organise::TheAddon>(ORGANISE, "Collections and tags", "stack")
}

/// The add-on for collections and tags at work beside a made-up host, whose own add-ons stay as the test made them.
pub fn beside(theirs: HostParts, paths: AppPaths, now: WallTime) -> HostParts {
    let HostParts { line: other, kept, starts, programs, setup } = theirs;
    let line = move |wake: Wake| -> Box<dyn Line> {
        let (stage, beside) = (filed(paths, now), Beside::default());
        let own = Box::new(Staged { stage, beside, wake: Arc::clone(&wake) });
        let theirs = other(wake);
        let (own_ids, lists) = (RefCell::default(), RefCell::default());
        Box::new(Both { own, theirs, own_ids, lists, has_heard_them: Cell::new(false) })
    };
    HostParts { line: Box::new(line), kept, starts, programs, setup }
}

/// Two hosts as one line: what is about the add-on goes to its own, everything else to the other.
struct Both {
    own: Box<dyn Line>,
    theirs: Box<dyn Line>,
    /// The views and the questions that are its own.
    own_ids: RefCell<(HashSet<ViewId>, HashSet<u64>)>,
    /// What each of them lists, its own second.
    lists: RefCell<[Vec<AddonState>; 2]>,
    has_heard_them: Cell<bool>,
}

impl Both {
    /// Whether `message` is for its own host; `None` for both.
    fn is_own(&self, message: &ToHost) -> Option<bool> {
        let (views, asks) = &mut *self.own_ids.borrow_mut();
        Some(match message {
            ToHost::Show { view, addon, .. } => {
                let is_own = addon == ORGANISE;
                if is_own {
                    views.insert(*view);
                }
                is_own
            }
            ToHost::Hide(view) | ToHost::Act { view, .. } => views.contains(view),
            ToHost::Run(Whose { addon, .. }) | ToHost::Switch { addon, .. } => addon == ORGANISE,
            ToHost::Answer { ask, .. } => asks.contains(ask),
            ToHost::ClipsChanged(_) | ToHost::Language(_) | ToHost::Day => return None,
            _ => false,
        })
    }

    fn listed(&self, at: usize, addons: Vec<AddonState>) -> Vec<AddonState> {
        let mut lists = self.lists.borrow_mut();
        self.has_heard_them.set(self.has_heard_them.get() || at == 0);
        lists[at] = addons;
        lists.concat()
    }
}

impl Link for Both {
    fn send(&self, message: ToHost) {
        let is_own = self.is_own(&message);
        if is_own != Some(false) {
            self.own.send(message.clone());
        }
        if is_own != Some(true) {
            self.theirs.send(message);
        }
    }

    fn receive(&self) -> Option<FromHost> {
        match self.theirs.receive() {
            Some(FromHost::Addons(addons)) => {
                return Some(FromHost::Addons(self.listed(0, addons)));
            }
            Some(FromHost::Welcome { contract, addons }) => {
                return Some(FromHost::Welcome { contract, addons: self.listed(0, addons) });
            }
            None => {}
            said => return said,
        }
        loop {
            match self.own.receive()? {
                FromHost::Addons(addons) => {
                    let all = self.listed(1, addons);
                    // A host says all it has at once, so the other one comes first.
                    if self.has_heard_them.get() {
                        return Some(FromHost::Addons(all));
                    }
                }
                FromHost::Ask { ask, addon, op } => {
                    self.own_ids.borrow_mut().1.insert(ask);
                    return Some(FromHost::Ask { ask, addon, op });
                }
                said => return Some(said),
            }
        }
    }
}

impl Line for Both {
    fn state(&self) -> State {
        self.theirs.state()
    }

    fn start(&self) {
        self.theirs.start();
    }

    fn rest(&self) {
        self.theirs.rest();
    }
}

/// The collections `clip` is in by hand, by path ("Highlights / Aces"), as the library and
/// `collections.json` have them.
pub fn collections_of(app: &App, clip: ClipId) -> Vec<(CollectionId, String)> {
    let tree = Collections::load(&app.sources.paths);
    let path = |id: CollectionId| {
        let up = std::iter::successors(tree.get(id), |own| tree.get(own.parent()?));
        let mut names: Vec<&str> = up.map(Collection::name).collect();
        names.reverse();
        names.join(" / ")
    };
    let entry = app.library.entry(clip).expect("the clip");
    entry.sidecar.collections.iter().map(|id| (*id, path(*id))).collect()
}

/// Another program has the clip's file open: the clip keeps its tags, the line says why, and its
/// button tries the same change again.
#[test]
fn a_tag_that_was_not_written_is_tried_again_from_its_line() {
    /// `FILE_SHARE_READ`: the others may read, and not write.
    const READ: u32 = 1;

    let world = World::new("organise-retry");
    world.write_clips(&[Clip::new(1), Clip::new(2)]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    let clip = ClipId::from_u128(2);
    let sidecar = stage.harness.state().library.entry(clip).unwrap().sidecar_path.clone();
    let held = fs::OpenOptions::new().read(true).share_mode(READ).open(sidecar).unwrap();

    stage.harness.get_by_label_contains("Round 2,").focus();
    stage.settle();
    stage.harness.key_press(Key::T);
    stage.settle();
    stage.harness.get_by_role_and_label(Role::TextInput, "Add a tag").type_text("ace");
    stage.harness.step();
    stage.harness.key_press(Key::Enter);
    let words = "Could not change the tags of \u{201c}Round 2\u{201d}: ";
    stage.until_drawn("the line", |own| own.harness.query_by_label_contains(words).is_some());
    let tags = |stage: &super::Stage| {
        stage.harness.state().library.entry(clip).unwrap().sidecar.tags.clone()
    };
    assert_eq!(tags(&stage), [""; 0]);
    assert!(stage.harness.query_by_label("Open folder").is_some(), "where its files are");

    drop(held);
    stage.harness.get_by_role_and_label(Role::Button, "Retry").click();
    stage.settle();
    assert_eq!(tags(&stage), ["ace"]);
    assert!(stage.harness.query_by_label_contains(words).is_none(), "the line is gone");
}

/// The window was left on a collection, without the clips of the one in it, by the Backspin that
/// kept collections itself: this one opens on the same wall, and the files are as they were.
#[test]
fn the_wall_opens_on_the_collection_an_earlier_backspin_was_left_on() {
    let world = World::new("organise-left-on");
    let paths = world.scratch.paths();
    let mut tree = Collections::new();
    let highlights = tree.create("Highlights", None);
    let aces = tree.create("Aces", Some(highlights));
    tree.save(&paths);
    for (clip, collection) in [(1, highlights), (2, aces)] {
        let entry = Clip::new(clip).write(&paths);
        library::update_sidecar(&Catalogue::of(&paths), &entry, |own| {
            own.collections.push(collection);
        })
        .unwrap();
    }
    Clip::new(3).write(&paths);
    let left = serde_json::json!({
        "library": { "collection": highlights },
        "collections_rail": true,
        "without_sub_collections": [highlights],
    });
    let kept = paths.ui_state_file();
    fs::create_dir_all(kept.parent().unwrap()).unwrap();
    fs::write(kept, left.to_string()).unwrap();
    let definitions = || fs::read(paths.config_dir().join("collections.json")).unwrap();
    let written = definitions();
    world.recorder.serve();

    let mut stage = world.start();
    stage.settle();
    let shown: Vec<ClipId> = stage.cards().into_iter().map(|(clip, _)| clip).collect();
    assert_eq!(shown, [ClipId::from_u128(1)]);
    let switch = stage.harness.get_by_role_and_label(Role::Switch, "Include sub-collections");
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::False));
    assert_eq!(definitions(), written);
}

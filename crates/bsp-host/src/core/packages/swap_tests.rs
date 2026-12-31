//! A package takes the place of an add-on at work, and what becomes of one that waits for it, on a
//! [`Stage`].

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use backspin_contract::CONTRACT;
use backspin_contract::link::{FromHost, JobState};
use backspin_contract::message::{Changed, FromAddon, Ticket, ToAddon};
use backspin_contract::package::Package;
use bsp_ipc::{ClientId, FromClient, HostClient};
use bsp_store::packages::arriving::is_unfinished;
use bsp_store::packages::{CODE_FILE, PACKAGE_FILE};

use crate::Seams;
use crate::core::Event;
use crate::core::stage::{Here, Stage, window, with_own};
use crate::module::{page, showing};
use crate::runner::mail::Letter;
use crate::testing::{InTest, Natives};
use crate::work::Key;

type Window = (HostClient, Receiver<FromHost>);

/// Does what the core does with each event until `is_it`, that one too; how many turns were over
/// ([`done`]) that counted.
fn until(stage: &mut Stage, is_it: impl Fn(&Event) -> bool) -> usize {
    let mut turns = 0;
    loop {
        let event = stage.arrived.recv().unwrap();
        if let Event::Said { addon, run, said, .. } = &event {
            turns += usize::from(*said == done() && stage.core.current(addon, *run).is_some());
        }
        let is_last = is_it(&event);
        stage.core.take(event);
        stage.core.swap();
        if is_last {
            return turns;
        }
    }
}

fn is_arrived(event: &Event) -> bool {
    matches!(event, Event::Arrived { .. })
}

fn is_held(event: &Event) -> bool {
    matches!(event, Event::Held { .. })
}

/// What an add-on says at the end of a turn.
fn done() -> Vec<FromAddon> {
    vec![FromAddon::Cancel(Ticket(9))]
}

/// Has the add-on `bad` do a turn.
fn wakes(stage: &mut Stage) {
    stage.core.wake("bad", Letter::Message(ToAddon::Changed(Changed::Settings)));
}

/// The version of the add-on `bad`, and its start.
fn now(stage: &Stage) -> (String, Option<u64>) {
    let own = &stage.core.addons["bad"];
    (own.package.version.clone(), own.up.as_ref().map(|up| up.run))
}

/// Has version 2.0.0 of the add-on `bad` installed.
fn install(stage: &mut Stage, client: ClientId) {
    let folder = stage.own.paths.local_dir().join("newer");
    fs::create_dir_all(&folder).unwrap();
    let package = Package {
        id: "bad".to_owned(),
        name: "bad".to_owned(),
        version: "2.0.0".to_owned(),
        contract: CONTRACT,
        has_code: true,
        setup: page(),
        ..Package::default()
    };
    fs::write(folder.join(PACKAGE_FILE), serde_json::to_vec(&package).unwrap()).unwrap();
    fs::write(folder.join(CODE_FILE), showing(2, "")).unwrap();
    stage.core.install(client, folder.display().to_string(), None);
}

/// The add-on `bad` in the middle of a turn, whose end the test says, and version 2.0.0 of it, which is
/// ready to take its place.
struct Busy {
    stage: Stage,
    begun: Receiver<()>,
    goes_on: Sender<()>,
    /// The one that works.
    before: (String, Option<u64>),
    /// How often the recorder was to read the packages again.
    reread: Arc<AtomicUsize>,
    app: Window,
}

impl Busy {
    fn new(name: &str) -> Self {
        let ((begins, begun), (goes_on, may)) = (channel(), channel());
        let ends = Arc::new(Mutex::new((begins, may)));
        let native: Natives = Arc::new(move |_, _| {
            let ends = Arc::clone(&ends);
            Box::new(move |message| match message {
                ToAddon::Setup => {
                    vec![FromAddon::Setup { contract: CONTRACT, setup: Box::new(page()) }]
                }
                ToAddon::Changed(Changed::Settings) => {
                    let (begins, may) = &*ends.lock().unwrap();
                    begins.send(()).unwrap();
                    may.recv().unwrap();
                    done()
                }
                _ => Vec::new(),
            })
        });
        let in_test = InTest { native: Some(native), ..InTest::default() };
        let reread = Arc::new(AtomicUsize::new(0));
        let counts = Arc::clone(&reread);
        let rereads = Box::new(move || _ = counts.fetch_add(1, Ordering::SeqCst));
        let seams = Seams { rereads, in_test, ..Seams::default() };
        let mut stage = with_own(name, page(), &showing(1, ""), (Box::new(Here), seams));
        let Stage { core, arrived, pipe, .. } = &mut stage;
        let app = window(core, arrived, pipe);
        let client = *stage.core.clients.keys().next().unwrap();
        stage.core.switch("bad", true);
        wakes(&mut stage);
        begun.recv().unwrap();
        let before = now(&stage);
        assert!(before.1.is_some());

        install(&mut stage, client);
        until(&mut stage, is_arrived);
        assert_eq!(now(&stage), before, "it is in the middle of something");
        Self { stage, begun, goes_on, before, reread, app }
    }
}

/// Regression: a new version took the place of an add-on in the middle of its work: what it said last
/// did not count, and the clip the recorder made for it ended.
#[test]
fn a_new_version_waits_for_the_turn_and_for_what_the_add_on_has_under_way() {
    let Busy { mut stage, begun, goes_on, before, app: _app, .. } = Busy::new("swap-waits");
    let run = before.1.unwrap();
    let key = Key { addon: "bad".to_owned(), run, ticket: Ticket(1) };
    // By the end of this turn the recorder is at something for it.
    stage.core.orders.insert("clip".to_owned(), key);
    goes_on.send(()).unwrap();
    assert_eq!(until(&mut stage, is_held), 1, "what it said in that turn counts");
    assert_eq!(now(&stage), before);
    wakes(&mut stage);
    begun.recv().unwrap();
    goes_on.send(()).unwrap();
    until(&mut stage, |event| matches!(event, Event::Said { .. }));
    assert_eq!(now(&stage), before, "it works on meanwhile");

    stage.core.orders.clear();
    stage.core.swap();
    // With its thread's word, or before that where it rests: it has nothing left to do.
    while now(&stage).0 != "2.0.0" {
        until(&mut stage, |_| true);
    }
}

/// What the user sees in it stands in its `State`, which would go with a new start.
#[test]
fn an_add_on_goes_on_as_it_was_when_the_new_version_cannot_take_its_place() {
    let Busy { mut stage, begun, goes_on, before, app, .. } = Busy::new("swap-refused");
    // Somebody deletes it while it waits.
    let on_its_way = stage.own.paths.user_packages_dir().with_extension("new");
    fs::remove_dir_all(on_its_way).unwrap();
    goes_on.send(()).unwrap();
    until(&mut stage, is_held);
    let failed = |notice| matches!(notice, FromHost::Failed { what, .. } if what == "install");
    assert!(app.1.iter().any(failed));
    assert_eq!(now(&stage), before);
    wakes(&mut stage);
    begun.recv().unwrap();
    goes_on.send(()).unwrap();
    assert_eq!(until(&mut stage, |event| matches!(event, Event::Said { .. })), 1);
}

/// Regression: the recorder heard of a new version from the window alone, so it went on with the rules
/// of the one before when the window was closed first.
#[test]
fn a_new_version_that_waits_comes_without_a_window_and_the_recorder_hears_of_it() {
    let Busy { mut stage, goes_on, before, reread, app, .. } = Busy::new("swap-no-window");
    drop(app);
    until(&mut stage, |event| matches!(event, Event::Client(_, FromClient::Gone)));
    stage.core.leave();
    assert!(!stage.core.is_over, "it is under way");
    stage.core.tell_recorder();
    assert_eq!((now(&stage), reread.load(Ordering::SeqCst)), (before, 0));

    goes_on.send(()).unwrap();
    until(&mut stage, is_held);
    assert_eq!(now(&stage).0, "2.0.0");
    stage.core.tell_recorder();
    stage.core.tell_recorder();
    assert_eq!(reread.load(Ordering::SeqCst), 1);
    stage.core.leave();
    assert!(stage.core.is_over);
}

/// The version that waited for it goes with it.
#[test]
fn an_add_on_that_was_uninstalled_does_not_come_back_with_its_new_version() {
    let Busy { mut stage, goes_on, app: _app, .. } = Busy::new("swap-uninstalled");
    let client = *stage.core.clients.keys().next().unwrap();
    let key = Key { addon: "bad".to_owned(), run: 0, ticket: Ticket(1) };
    let job = JobState { id: 1, addon: "bad".to_owned(), ..JobState::default() };
    stage.core.jobs.insert(1, (key, job));
    stage.core.remove(client, "bad");
    stage.core.jobs.clear();
    goes_on.send(()).unwrap();
    stage.core.swap();
    assert!(!stage.core.addons.contains_key("bad"));
    assert!(!is_unfinished(&stage.own.paths), "nothing of it stays on the disk");
}

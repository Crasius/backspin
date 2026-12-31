//! What one add-on gives to a point of another in the host itself: each on a thread of its own, with
//! one that breaks in the middle.

use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use backspin::contract::link::{About, SPEAKS, ToHost, Who};
use backspin::contract::message::{Changed, FromAddon, Ticket, ToAddon, ViewId};
use backspin::contract::op::Op;
use backspin::contract::package::{Package, Setup};
use backspin::contract::place::{Content, Contribution, Place, Subject};
use backspin::contract::point::{Gift, Point};
use backspin::contract::view::{Kind, Node, TextStyle};
use backspin::contract::{Blob, CONTRACT, answer, decode, encode};
use bsp_cloud::KeyStore;
use bsp_host::testing::{InTest, Native, Natives};
use bsp_host::{Compile, Host, Launch, Seams};
use bsp_ipc::HostClient;
use bsp_store::packages::{PACKAGE_FILE, SHIPPED_FOLDER};
use bsp_wasm::Limits;

use crate::page::Scratch;

const READS: Ticket = Ticket(1);
const MATCH: u8 = 7;

fn marks() -> Point {
    Point { name: "league.marks/1".to_owned(), shape: 1 }
}

fn setup(place: Place) -> Setup {
    let contributions = vec![Contribution::new("own", place, "Own")];
    Setup { contributions, ..Setup::default() }
}

fn shown(view: ViewId, revision: u64, content: &Content) -> FromAddon {
    FromAddon::Shown { view, revision, content: Blob(encode(content)) }
}

/// Reads the point while its page is open, and tells the test what it hears.
fn reader(heard: Sender<Vec<(String, Option<u8>)>>) -> Native {
    Box::new(move |message| match message {
        ToAddon::Setup => {
            let setup = Box::new(setup(Place::Page));
            vec![FromAddon::Setup { contract: CONTRACT, setup }]
        }
        ToAddon::Show { view, .. } => {
            let (point, about) = (marks(), Blob(vec![MATCH]));
            let op = Op::Point { point, about, within: None };
            let page: Node = Kind::text("Marks", TextStyle::default()).into();
            vec![shown(view, 1, &Content::View(page)), FromAddon::Do { ticket: READS, op }]
        }
        ToAddon::Progress { ticket: READS, data } => {
            let read = |own: Gift| (own.addon, own.value.map(|own| decode(&own.0).unwrap()));
            let gifts = answer::GIFTS.read(&data).unwrap().into_iter().map(read).collect();
            let _over = heard.send(gifts);
            Vec::new()
        }
        ToAddon::Hide(_) => vec![FromAddon::Cancel(READS)],
        _ => Vec::new(),
    })
}

/// Gives a number for each time it was started, once the other end of `held` is gone, and breaks when
/// the clips change; it says so when nobody wants to know it any more.
fn giver(started: u8, held: Option<Receiver<()>>, closed: Sender<ViewId>) -> Native {
    Box::new(move |message| match message {
        ToAddon::Setup => {
            let setup = Box::new(setup(Place::Point(marks())));
            vec![FromAddon::Setup { contract: CONTRACT, setup }]
        }
        ToAddon::Show { view, subject, .. } => {
            assert_eq!(subject, Subject::Own(Blob(vec![MATCH])));
            let _gone = held.as_ref().map(Receiver::recv);
            vec![shown(view, 1, &Content::Value(Blob(encode(&started))))]
        }
        ToAddon::Hide(view) => {
            let _over = closed.send(view);
            Vec::new()
        }
        ToAddon::Changed(Changed::Day) => {
            std::panic::resume_unwind(Box::new("it breaks"));
        }
        _ => Vec::new(),
    })
}

/// Nothing is compiled: the add-ons run in this process.
struct NoCompiler;

impl Compile for NoCompiler {
    fn compile(&self, _: &[u8], _: &Path) -> Result<(), String> {
        Err("the add-ons run in the test".to_owned())
    }
}

struct Running {
    app: HostClient,
    heard: Receiver<Vec<(String, Option<u8>)>>,
    closed: Receiver<ViewId>,
    _host: Host,
    _scratch: Scratch,
}

/// A host with the one that reads and two that give, all off, and an app at its pipe.
fn running() -> Running {
    running_but_held(0).1
}

/// The same where the giver that starts as this one does not answer before the test lets go of the
/// other end. The reader hears only the last of what came before it looked, so a test that waits for
/// the time between two answers has to hold the second one.
fn running_but_held(start: u8) -> (Sender<()>, Running) {
    let (lets_go, held) = channel();
    let (to_heard, heard) = channel();
    let (to_closed, closed) = channel();
    let ends = Mutex::new((to_heard, to_closed, 0_u8, Some(held)));
    let native = move |id: &str, _| {
        let mut ends = ends.lock().unwrap();
        if id == "league" {
            return reader(ends.0.clone());
        }
        ends.2 += 1;
        let held = if ends.2 == start { ends.3.take() } else { None };
        giver(ends.2, held, ends.1.clone())
    };
    let scratch = Scratch::new();
    let gives = || Place::Point(marks());
    let all = [
        ("league", "league", Place::Page),
        ("tips", "tips", gives()),
        ("notes", "zettel", gives()),
    ];
    let all = all.map(|(id, name, place)| Package {
        id: id.to_owned(),
        name: name.to_owned(),
        contract: CONTRACT,
        has_code: true,
        setup: setup(place),
        ..Package::default()
    });
    let (host, pipe) = host_with(&scratch, &all, Arc::new(native));
    let app = HostClient::connect(&pipe, |_| {}).unwrap();
    app.send(&ToHost::Hello { who: Who::App, contract: CONTRACT, speaks: SPEAKS }).unwrap();
    (lets_go, Running { app, heard, closed, _host: host, _scratch: scratch })
}

/// A host with these packages, all off, that runs them by `native`, and the name of its pipe.
pub fn host_with(scratch: &Scratch, packages: &[Package], native: Natives) -> (Host, String) {
    let programs = scratch.0.join("programs");
    for package in packages {
        let folder = programs.join(SHIPPED_FOLDER).join(&package.id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(PACKAGE_FILE), serde_json::to_vec(package).unwrap()).unwrap();
    }
    let pipe = format!(r"\\.\pipe\{}", scratch.name());
    let in_test = InTest { native: Some(native), ..InTest::default() };
    let host = Host::start(Launch {
        paths: scratch.paths(),
        programs,
        pipe: pipe.clone(),
        compiler: Box::new(NoCompiler),
        secrets: Box::new(|_| KeyStore::in_memory()),
        limits: Limits::default(),
        seams: Seams { in_test, ..Seams::default() },
        language: &bsp_i18n::LANGUAGES[0],
        stays: true,
    });
    (host.unwrap(), pipe)
}

impl Running {
    fn send(&self, message: &ToHost) {
        self.app.send(message).unwrap();
    }

    fn switch(&self, addon: &str, is_on: bool) {
        self.send(&ToHost::Switch { addon: addon.to_owned(), is_on });
    }

    /// Opens the page that reads the point.
    fn opens_the_page(&self) {
        let (addon, contribution) = ("league".to_owned(), "own".to_owned());
        self.send(&ToHost::Show { view: ViewId(1), addon, contribution, about: About::None });
    }

    /// Waits until the reader hears exactly this.
    fn hears(&self, gifts: &[(&str, Option<u8>)]) {
        let is_it = |own: &Vec<(String, Option<u8>)>| {
            own.iter().map(|(addon, value)| (addon.as_str(), *value)).eq(gifts.iter().copied())
        };
        while !is_it(&self.next()) {}
    }

    /// What the reader hears next.
    fn next(&self) -> Vec<(String, Option<u8>)> {
        self.heard.recv().unwrap()
    }

    /// The names of those who give, in the order the reader has them, once both have given.
    fn both_give(&self) -> Vec<String> {
        loop {
            let gifts = self.next();
            if gifts.len() == 2 && gifts.iter().all(|(_, value)| value.is_some()) {
                return gifts.into_iter().map(|(addon, _)| addon).collect();
            }
        }
    }
}

#[test]
fn who_gives_is_started_for_it_and_ends_with_the_page_that_reads_it() {
    let (lets_go, own) = running_but_held(1);
    own.switch("league", true);
    own.opens_the_page();
    own.hears(&[]);
    own.switch("tips", true);
    own.hears(&[("tips", None)]);
    drop(lets_go);
    own.hears(&[("tips", Some(1))]);

    own.switch("tips", false);
    own.hears(&[]);
    own.switch("tips", true);
    own.hears(&[("tips", Some(2))]);
    own.send(&ToHost::Hide(ViewId(1)));
    own.closed.recv().unwrap();
}

#[test]
fn what_one_that_breaks_gave_goes_and_the_next_start_gives_it_again() {
    let (lets_go, own) = running_but_held(2);
    own.switch("league", true);
    own.switch("tips", true);
    own.opens_the_page();
    own.hears(&[("tips", Some(1))]);
    own.send(&ToHost::Day);
    own.hears(&[("tips", None)]);
    drop(lets_go);
    own.hears(&[("tips", Some(2))]);
    // The third end by itself is for the user to look at, and its part goes until then.
    own.send(&ToHost::Day);
    own.hears(&[("tips", Some(3))]);
    own.send(&ToHost::Day);
    own.hears(&[]);
}

/// Regression: they stood by the names the user reads, so another language put them in another order.
#[test]
fn who_gives_stands_in_the_users_order() {
    let own = running();
    for id in ["league", "tips", "notes"] {
        own.switch(id, true);
    }
    own.opens_the_page();
    assert_eq!(own.both_give(), ["zettel", "tips"], "by their ids, `notes` and `tips`");
    own.send(&ToHost::OrderAddons(vec!["tips".to_owned()]));
    assert_eq!(own.both_give(), ["tips", "zettel"]);
}

/// Regression: the next version was asked for what the one before it had been asked, and what that had
/// given stood there until then.
#[test]
fn what_a_replaced_one_gave_is_gone_before_the_next_one_answers() {
    let (lets_go, own) = running_but_held(2);
    own.switch("league", true);
    own.switch("tips", true);
    own.opens_the_page();
    own.hears(&[("tips", Some(1))]);
    own.send(&ToHost::Reload { addon: "tips".to_owned() });
    own.hears(&[("tips", None)]);
    drop(lets_go);
    own.hears(&[("tips", Some(2))]);
}

/// Regression: one the user has to look at counted as somebody who gives, so its part came and went with
/// every match.
#[test]
fn one_that_is_paused_is_nobody_who_gives() {
    let own = running();
    own.switch("league", true);
    own.switch("tips", true);
    own.opens_the_page();
    for start in 1..=3 {
        own.hears(&[("tips", Some(start))]);
        own.send(&ToHost::Day);
    }
    own.hears(&[]);
    own.send(&ToHost::Hide(ViewId(1)));
    own.opens_the_page();
    assert_eq!(own.next(), [], "nobody is on the way");
    // The user starts it again.
    own.switch("tips", true);
    own.hears(&[("tips", Some(4))]);
}

//! A look at the versions there are, from the click to what a window sees, with our place on the web on
//! this PC.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use backspin_contract::CONTRACT;
use backspin_contract::link::{
    AddonState, Agreed, FromHost, Looks, NewVersion, Step, ToHost, Updates, Who,
};
use backspin_contract::package::{Permission, Wish};
use bsp_i18n::t;
use bsp_signed::testing::{PUBLISHED, Pair, RESERVE, list_by, sign};
use bsp_signed::{List, Offer, Signed};
use bsp_store::packages::SHIPPED_FOLDER;
use bsp_wasm::Limits;
use semver::Version;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::Seams;
use crate::support::module::{page, showing};
use crate::support::{self, App, Place};
use crate::testing::{Doors, InTest};

/// What lies at a path.
#[derive(Clone)]
enum Lies {
    File(Vec<u8>),
    /// The request is sent on.
    At(&'static str),
    /// This much of it, and then the line is cut.
    Broken(Vec<u8>),
}

/// Our place on the web, and the one it sends requests on to.
struct Shelf {
    lies: Arc<Mutex<BTreeMap<String, Lies>>>,
    /// The head of every request.
    asked: Arc<Mutex<Vec<String>>>,
    door: String,
}

const LIST: &str = "/addons/addons.list";
const PACKAGE: &str = "/addons/own-1.1.0.bspaddon";

impl Shelf {
    fn new() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let door = format!("http://{}", listener.local_addr().unwrap());
        let (lies, asked) = (Arc::<Mutex<BTreeMap<_, _>>>::default(), Arc::<Mutex<_>>::default());
        let own = Self { lies: Arc::clone(&lies), asked: Arc::clone(&asked), door };
        thread::spawn(move || {
            for line in listener.incoming() {
                serve(&line.unwrap(), &lies, &asked);
            }
        });
        own
    }

    fn put(&self, path: &str, lies: Lies) {
        self.lies.lock().unwrap().insert(path.to_owned(), lies);
    }

    fn list(&self, list: &List, by: &Pair) {
        self.put(LIST, Lies::File(list_by(by, list)));
    }

    /// The paths asked for since the last look.
    fn asked(&self) -> Vec<String> {
        let heads = std::mem::take(&mut *self.asked.lock().unwrap());
        heads.iter().map(|head| head.split(' ').nth(1).unwrap().to_owned()).collect()
    }

    fn seams(&self) -> Seams {
        let door = |host| (host, self.door.clone());
        let all = ["backspin-clips.com", "files.example", "127.0.0.1"].map(door);
        let doors = Doors(Arc::new(all.to_vec()));
        Seams { in_test: InTest { doors, ..InTest::default() }, ..Seams::default() }
    }
}

fn serve(mut line: &TcpStream, lies: &Mutex<BTreeMap<String, Lies>>, asked: &Mutex<Vec<String>>) {
    let mut head = String::new();
    let mut reads = BufReader::new(line);
    while !head.ends_with("\r\n\r\n") {
        if reads.read_line(&mut head).unwrap() == 0 {
            return;
        }
    }
    let path = head.split(' ').nth(1).unwrap().to_owned();
    asked.lock().unwrap().push(head);
    let own = lies.lock().unwrap().get(&path).cloned();
    let (status, more, length, body) = match own {
        None => ("404 Not Found", String::new(), 0, Vec::new()),
        Some(Lies::At(to)) => ("302 Found", format!("Location: {to}\r\n"), 0, Vec::new()),
        Some(Lies::File(bytes)) => ("200 OK", String::new(), bytes.len(), bytes),
        Some(Lies::Broken(bytes)) => ("200 OK", String::new(), bytes.len() + 1, bytes),
    };
    let head =
        format!("HTTP/1.1 {status}\r\n{more}Content-Length: {length}\r\nConnection: close\r\n\r\n");
    // Whoever has read enough of it hangs up.
    let _over = line.write_all(&[head.as_bytes(), &body].concat());
}

/// Writes a version of the add-on `own` that may do `wishes`.
fn version(folder: &Path, version: &str, wishes: &[Permission]) {
    let mut setup = page();
    let wish = |own: &Permission| Wish { permission: own.clone(), reason: "to try".to_owned() };
    setup.permissions = wishes.iter().map(wish).collect();
    support::write_package(folder, "own", &showing(1, ""), setup);
    support::set_version(folder, version);
}

/// The package in `folder`, signed and as one file, and what the list says of it.
fn packed(folder: &Path, version: &str) -> (Vec<u8>, Offer) {
    sign(folder);
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for item in fs::read_dir(folder).unwrap().map(|item| item.unwrap()) {
        let name = item.file_name().into_string().unwrap();
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&fs::read(item.path()).unwrap()).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let signed = Signed::of(&bytes);
    let offer = Offer {
        name: "Own".to_owned(),
        version: Version::parse(version).unwrap(),
        backspin: Version::new(0, 0, 0),
        contract: CONTRACT,
        file: format!("own-{version}.bspaddon"),
        bytes: signed.bytes,
        sha256: signed.sha256,
        news: [("en", "Finds more."), ("de", "Findet mehr.")]
            .map(|(language, news)| (language.to_owned(), news.to_owned()))
            .into(),
        needs: Vec::new(),
        offers: std::collections::BTreeSet::new(),
    };
    (bytes, offer)
}

/// Version 1.0.0 came with Backspin, and 1.1.0, which may do `wishes`, lies on the shelf: the offer of
/// it.
fn with_newer(place: &Place, shelf: &Shelf, wishes: &[Permission]) -> Offer {
    version(&place.programs.join(SHIPPED_FOLDER).join("own"), "1.0.0", &[]);
    let newer = place.paths.local_dir().join("newer");
    version(&newer, "1.1.0", wishes);
    let (bytes, offer) = packed(&newer, "1.1.0");
    shelf.put(PACKAGE, Lies::At("https://files.example/own"));
    shelf.put("/own", Lies::File(bytes));
    offer
}

/// Waits until the window hears that of the versions there are.
fn hears<T>(app: &App, pick: impl Fn(&Updates) -> Option<T>) -> T {
    app.until(|notice| match notice {
        FromHost::Updates(updates) => pick(&updates),
        _ => None,
    })
}

/// Looks, and waits for how that went.
fn look(app: &App) -> Updates {
    app.send(ToHost::LookForUpdates);
    hears(app, |own| (own.looks == Looks::Looking).then_some(()));
    hears(app, |own| (own.looks != Looks::Looking).then(|| own.clone()))
}

/// Has the host load the newest version of `own`; how that went.
fn update(app: &App) -> Step {
    app.send(ToHost::Update { addon: "own".to_owned() });
    hears(app, |updates| {
        let own = updates.versions.iter().find(|own| own.addon == "own")?;
        matches!(own.step, Step::Done | Step::Failed(_)).then(|| own.step.clone())
    })
}

fn is_version(own: &AddonState, version: &str) -> bool {
    own.package.version == version
}

#[test]
fn a_newer_version_comes_with_two_clicks_and_nothing_is_asked_for_before() {
    let (place, shelf) = (Place::new("look"), Shelf::new());
    let offer = with_newer(&place, &shelf, &[]);
    shelf.list(&List::empty().with("own", offer.clone()).unwrap(), &PUBLISHED);
    let _host = place.host(Limits::default(), shelf.seams());
    let app = place.app(Who::App);
    app.start("own");
    assert_eq!(shelf.asked(), [""; 0]);

    let seen = look(&app);
    assert_eq!(seen.looks, Looks::Done);
    let newer = NewVersion {
        addon: "own".to_owned(),
        name: "Own".to_owned(),
        version: "1.1.0".to_owned(),
        before: Some("1.0.0".to_owned()),
        bytes: offer.bytes,
        news: "Finds more.".to_owned(),
        ..NewVersion::default()
    };
    assert_eq!(seen.versions, [newer]);
    let head = shelf.asked.lock().unwrap()[0].to_lowercase();
    assert!(head.contains("user-agent: backspin\r\n"), "it says who asks and no more: {head}");
    assert_eq!(shelf.asked(), [LIST]);

    assert_eq!(update(&app), Step::Done);
    let now = app.stands("own", |own| is_version(own, "1.1.0"));
    assert!(now.is_ours && now.is_on && now.came_with.as_deref() == Some("1.0.0"));
    assert_eq!(shelf.asked(), [PACKAGE, "/own"]);
    assert_eq!(look(&app).versions, [], "there is nothing newer than that");
}

#[test]
fn one_that_went_back_is_offered_again() {
    let (place, shelf) = (Place::new("look-again"), Shelf::new());
    let offer = with_newer(&place, &shelf, &[]);
    shelf.list(&List::empty().with("own", offer).unwrap(), &PUBLISHED);
    let _host = place.host(Limits::default(), shelf.seams());
    let app = place.app(Who::App);
    app.start("own");
    look(&app);
    assert_eq!(update(&app), Step::Done);
    app.send(ToHost::GoBack { addon: "own".to_owned() });
    hears(&app, |updates| {
        let mut all = updates.versions.iter();
        let is_it = |own: &NewVersion| own.before.as_deref() == Some("1.0.0");
        all.any(|own| is_it(own) && own.step == Step::Offered).then_some(())
    });
    assert_eq!(update(&app), Step::Done);
}

/// The yes and a second try take what came already.
#[test]
fn a_version_that_wants_more_is_loaded_once_and_waits_for_a_yes() {
    let (place, shelf) = (Place::new("look-asks"), Shelf::new());
    let offer = with_newer(&place, &shelf, &[Permission::ChangeClips]);
    shelf.list(&List::empty().with("own", offer).unwrap(), &PUBLISHED);
    let _host = place.host(Limits::default(), shelf.seams());
    let app = place.app(Who::App);
    app.start("own");

    let asks = || {
        // Without a look before: the list comes along.
        app.send(ToHost::Update { addon: "own".to_owned() });
        app.until(|notice| match notice {
            FromHost::WantsMore { path, addon, version, sum, wishes, opens, .. } => {
                let permissions = wishes.into_iter().map(|own| own.permission).collect();
                Some((path, Agreed { addon, version, sum, permissions, opens }))
            }
            _ => None,
        })
    };
    asks();
    assert_eq!(shelf.asked(), [LIST, PACKAGE, "/own"]);
    let (path, agreed) = asks();
    app.stands("own", |own| is_version(own, "1.0.0"));
    app.send(ToHost::Install { path: path.clone(), agreed: Some(agreed) });
    app.state("own", |own| is_version(own, "1.1.0"));
    assert_eq!(shelf.asked(), [""; 0]);
    assert!(!Path::new(&path).exists(), "what came goes once it is installed");
}

#[test]
fn whatever_goes_wrong_on_the_way_leaves_the_version_that_works() {
    let (place, shelf) = (Place::new("look-wrong"), Shelf::new());
    let offer = with_newer(&place, &shelf, &[]);
    let Some(Lies::File(whole)) = shelf.lies.lock().unwrap().get("/own").cloned() else { return };
    shelf.list(&List::empty().with("own", offer).unwrap(), &PUBLISHED);
    let _host = place.host(Limits::default(), shelf.seams());
    let app = place.app(Who::App);
    app.start("own");
    let mut other = whole.clone();
    other[40] ^= 1;
    let longer = [&whole[..], b"x"].concat();
    let half = whole[..whole.len() / 2].to_vec();
    shelf.put("/right", Lies::File(whole.clone()));
    let another = || t!("updates.other_file", name = "Own");
    let not_loaded = || t!("updates.not_loaded").to_owned();
    for (wrong, why) in [
        (Lies::File(other), another()),
        (Lies::File(longer), not_loaded()),
        (Lies::File(half.clone()), another()),
        (Lies::Broken(half), t!("updates.unreachable", host = "files.example")),
        // The right file, where anybody on the way could change it, or from this PC.
        (Lies::At("http://files.example/right"), not_loaded()),
        (Lies::At("https://127.0.0.1/right"), not_loaded()),
        // Round and round.
        (Lies::At("https://files.example/own"), not_loaded()),
    ] {
        shelf.put("/own", wrong);
        assert_eq!(update(&app), Step::Failed(why));
        app.stands("own", |own| is_version(own, "1.0.0"));
    }
    shelf.put("/own", Lies::File(whole));
    assert_eq!(update(&app), Step::Done);
}

#[test]
fn a_list_that_does_not_come_is_said_and_asked_for_again() {
    let (place, shelf) = (Place::new("look-none"), Shelf::new());
    let offer = with_newer(&place, &shelf, &[]);
    let _host = place.host(Limits::default(), shelf.seams());
    let app = place.app(Who::App);
    assert!(matches!(look(&app).looks, Looks::Failed(_)));
    shelf.put(LIST, Lies::File(b"<html>".to_vec()));
    assert!(matches!(look(&app).looks, Looks::Failed(_)));
    // Who wanted a version meanwhile hears it as well.
    app.send(ToHost::Update { addon: "own".to_owned() });
    app.until(|notice| matches!(notice, FromHost::Failed { .. }).then_some(()));
    shelf.list(&List::empty().with("own", offer).unwrap(), &PUBLISHED);
    let seen = look(&app);
    assert_eq!((seen.looks, seen.versions.len()), (Looks::Done, 1));
}

/// Whoever has our place could offer the list of a year ago, and with it the fault that was mended
/// since.
#[test]
fn an_earlier_list_hides_nothing_also_after_a_new_start() {
    let (place, shelf) = (Place::new("look-older"), Shelf::new());
    let offer = with_newer(&place, &shelf, &[]);
    let first = List::empty().with("other", offer.clone()).unwrap();
    let second = first.clone().with("own", offer).unwrap();
    for (at, list) in [&second, &first].into_iter().enumerate() {
        shelf.list(list, &PUBLISHED);
        let _host = place.host(Limits::default(), shelf.seams());
        let app = place.app(Who::App);
        let seen = look(&app).versions;
        assert!(seen.iter().any(|own| own.addon == "own"), "look {at}");
    }
}

#[test]
fn a_key_that_is_called_back_takes_its_updates_along() {
    let (place, shelf) = (Place::new("look-back"), Shelf::new());
    let offer = with_newer(&place, &shelf, &[]);
    let list = List::empty().with("own", offer).unwrap();
    shelf.list(&list, &PUBLISHED);
    let host = place.host(Limits::default(), shelf.seams());
    let app = place.app(Who::App);
    app.start("own");
    look(&app);
    assert_eq!(update(&app), Step::Done);

    let back = list.calling_back(&PUBLISHED.1);
    // The word of the key itself counts nothing.
    shelf.list(&back, &PUBLISHED);
    look(&app);
    app.stands("own", |own| is_version(own, "1.1.0"));
    // A damaged note of it is written anew.
    fs::write(place.paths.called_back_file(), "damaged").unwrap();
    shelf.list(&back, &RESERVE);
    app.send(ToHost::LookForUpdates);
    app.state("own", |own| is_version(own, "1.0.0") && own.is_on);
    drop((app, host));

    let _host = place.host(Limits::default(), shelf.seams());
    let app = place.app(Who::App);
    app.state("own", |own| is_version(own, "1.0.0"));
    shelf.list(&back, &PUBLISHED);
    assert!(matches!(look(&app).looks, Looks::Failed(_)), "for good");
}

#[test]
fn what_is_offered_goes_by_what_is_here() {
    let (place, shelf) = (Place::new("look-here"), Shelf::new());
    let offer = with_newer(&place, &shelf, &[]);
    // Somebody else's add-on by the name of one of ours.
    let theirs = place.paths.user_packages_dir().join("theirs");
    support::write_package(&theirs, "theirs", &showing(1, ""), page());
    let named =
        |own: Offer, version: &str| Offer { version: Version::parse(version).unwrap(), ..own };
    let later = Offer { backspin: Version::new(99, 0, 0), ..offer.clone() };
    let list = List::empty()
        .with("own", later)
        .and_then(|own| own.with("theirs", named(offer.clone(), "3.0.0")))
        .and_then(|own| own.with("absent", offer.clone()))
        .and_then(|own| own.with("strange", Offer { contract: CONTRACT + 90, ..offer }));
    shelf.list(&list.unwrap(), &PUBLISHED);
    let _host = place.host(Limits::default(), shelf.seams());
    let app = place.app(Who::App);
    let seen = look(&app).versions;
    let all: Vec<_> = seen
        .iter()
        .map(|own| (own.addon.as_str(), own.before.as_deref(), own.cannot.is_some()))
        .collect();
    let here = ("own", Some("1.0.0"), true);
    assert_eq!(all, [("absent", None, false), here, ("strange", None, true)]);
    // One there is no version of.
    app.send(ToHost::Update { addon: "nobody".to_owned() });
    app.until(|notice| match notice {
        FromHost::Failed { what, .. } => (what == "install").then_some(()),
        _ => None,
    });
}

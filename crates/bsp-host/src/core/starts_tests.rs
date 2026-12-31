//! The order of what the app hears. The test stands in for the core's thread and takes the events
//! itself, so everything a new start can do before the core gets to tell has happened.

#[path = "../../tests/support/module.rs"]
mod module;

use std::cell::Cell;
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, Cause, Condition, FromHost, SPEAKS, ToHost, Who, Whose};
use backspin_contract::message::{Changed, FromAddon, Ticket, ToAddon, ViewId, topic};
use backspin_contract::op::Question;
use backspin_contract::package::{Package, Permission, Setup, Wish};
use backspin_contract::place::{Content, Contribution, Place};
use backspin_contract::storage::{Folder, STORAGE, Storage};
use backspin_contract::view::Value;
use backspin_contract::{Blob, CONTRACT, encode};
use bsp_cloud::KeyStore;
use bsp_ipc::{HostClient, HostServer, PipeEvent};
use bsp_store::packages::{CODE_FILE, PACKAGE_FILE};
use bsp_wasm::{Engine, Limits};

use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_storage::pacing::Pacing;

use crate::core::clients::Open;
use crate::core::packages::seam;
use crate::core::{Core, Event, Then};
use crate::permission;
use crate::runner::code::{Codes, Kept};
use crate::runner::mail::Letter;
use crate::runner::seam as after;
use crate::scratch::Scratch;
use crate::{Compile, Launch, Made, RESTS_AFTER, Seams, Storages};

struct Here;

impl Compile for Here {
    fn compile(&self, module: &[u8], code: &Path) -> Result<(), String> {
        let made = Engine::new().and_then(|engine| engine.compile(module));
        fs::write(code, made.map_err(|error| error.to_string())?).map_err(|error| error.to_string())
    }
}

/// One that has the module of another version in the package's file by the time it begins.
struct Late(PathBuf);

impl Compile for Late {
    fn compile(&self, module: &[u8], code: &Path) -> Result<(), String> {
        fs::write(&self.0, module::showing(2, "")).map_err(|error| error.to_string())?;
        Here.compile(module, code)
    }
}

/// One that says when it begins with its first module, and is not done with it before the test lets go
/// of the other end.
struct Slow(Mutex<Option<(Sender<()>, Receiver<()>)>>);

impl Compile for Slow {
    fn compile(&self, module: &[u8], code: &Path) -> Result<(), String> {
        let first = self.0.lock().ok().and_then(|mut first| first.take());
        if let Some((begins, first)) = first {
            begins.send(()).map_err(|_| "nobody waits for it".to_owned())?;
            return first.recv().map_err(|_| "nobody wants it any more".to_owned());
        }
        Here.compile(module, code)
    }
}

/// A host whose thread is the test. It ends as one does, and then its folders go.
struct Stage {
    core: Core,
    arrived: Receiver<Event>,
    pipe: String,
    _events: Sender<Event>,
    _server: HostServer,
    /// The last one: it waits for what the core lets go of.
    own: Scratch,
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.core.end(&self.arrived);
        }
    }
}

/// A host with one package `bad`, that does what `code` says in every call.
fn with_one(name: &str, setup: Setup, code: &[u8]) -> Stage {
    with_own(name, setup, code, (Box::new(Here), Seams::default()))
}

/// [`with_one`] with a compiler and seams of the test's own.
fn with_own(
    name: &str,
    setup: Setup,
    code: &[u8],
    (compiler, seams): (Box<dyn Compile>, Seams),
) -> Stage {
    let own = Scratch::new(name);
    let folder = own.paths.user_packages_dir().join("bad");
    fs::create_dir_all(&folder).unwrap();
    let package = Package {
        id: "bad".to_owned(),
        name: "bad".to_owned(),
        contract: CONTRACT,
        has_code: true,
        setup,
        ..Package::default()
    };
    fs::write(folder.join(PACKAGE_FILE), serde_json::to_vec(&package).unwrap()).unwrap();
    fs::write(folder.join(CODE_FILE), code).unwrap();
    let pipe = format!(r"\\.\pipe\bsp-host-{name}-{}", std::process::id());
    let made = Made::of(Launch {
        paths: own.paths.clone(),
        programs: own.paths.local_dir().join("programs"),
        pipe: pipe.clone(),
        compiler,
        secrets: Box::new(|_| KeyStore::in_memory()),
        limits: Limits::default(),
        seams,
        language: &bsp_i18n::LANGUAGES[0],
        stays: true,
    });
    let Made { mut core, events, arrived, gone, server } = made.unwrap();
    core.find_addons();
    own.goes_after(gone);
    Stage { core, arrived, pipe, _events: events, _server: server, own }
}

/// Opens `file` so that nobody else can.
fn alone(file: &Path) -> File {
    OpenOptions::new().read(true).share_mode(0).open(file).unwrap()
}

/// A window the host has welcomed, and what it hears from then on.
fn window(
    core: &mut Core,
    arrived: &Receiver<Event>,
    pipe: &str,
) -> (HostClient, Receiver<FromHost>) {
    line(core, arrived, pipe, Who::App)
}

/// The line of `who`, whom the host has welcomed, and what it hears from then on.
fn line(
    core: &mut Core,
    arrived: &Receiver<Event>,
    pipe: &str,
    who: Who,
) -> (HostClient, Receiver<FromHost>) {
    let (seen, notices) = channel();
    let app = HostClient::connect(pipe, move |event| {
        if let PipeEvent::Notice(notice) = event {
            let _over = seen.send(notice);
        }
    });
    let app = app.unwrap();
    app.send(&ToHost::Hello { who, contract: CONTRACT, speaks: SPEAKS }).unwrap();
    while core.clients.is_empty() {
        core.take(arrived.recv().unwrap());
    }
    (app, notices)
}

/// Regression: an event that came while an add-on was loading went with the start that failed, so
/// it never heard of the clip that woke it.
#[test]
fn an_event_that_woke_an_add_on_waits_for_the_start_that_comes_up() {
    let setup = Setup { listens: vec![topic::CLIP_SAVED.to_owned()], ..Setup::default() };
    let works = module::Module::new(setup.clone());
    let works = works.on("Event", "", vec![FromAddon::Cancel(Ticket(9))]).made();
    let mut stage = with_one("kept-event", setup, &works);
    let Stage { core, arrived, own, .. } = &mut stage;
    // The first start does not get at its code.
    let held = alone(&own.paths.user_packages_dir().join("bad").join(CODE_FILE));
    core.switch("bad", true);
    let clip = Blob(encode(&ClipId(7)));
    core.publish(topic::CLIP_SAVED, &clip, None);
    core.publish(topic::GAME_ENDED, &Blob::default(), None);

    let ended = arrived.iter().find(|event| matches!(event, Event::Ended { .. })).unwrap();
    drop(held);
    core.take(ended);

    let is_quiet = |event: &Event| matches!(event, Event::Quiet { .. });
    let all: Vec<Event> = arrived.iter().take_while(|event| !is_quiet(event)).collect();
    let heard = all.iter().filter(|event| {
        let clip = [FromAddon::Cancel(Ticket(9))];
        matches!(event, Event::Said { said, .. } if *said == clip)
    });
    assert_eq!(heard.count(), 1, "it heard of the clip, once");
}

/// An add-on that is done waits for more before it rests, once: whatever comes meanwhile keeps it.
#[test]
fn an_add_on_rests_a_while_after_its_last_word() {
    let code = module::showing(1, "");
    let mut stage = with_one("rests-later", module::page(), &code);
    let Stage { core, arrived, .. } = &mut stage;
    core.parts.rests_after = RESTS_AFTER;
    core.switch("bad", true);
    let a_letter = || Letter::Message(ToAddon::Changed(Changed::Settings));
    let until_quiet = |core: &mut Core| {
        for event in arrived.iter() {
            let is_quiet = matches!(event, Event::Quiet { .. });
            core.take(event);
            if is_quiet {
                return;
            }
        }
    };
    let runs = |core: &Core| core.addons["bad"].up.is_some();
    // What is due after the while, as `Core::do_due` does it.
    let after_a_while = |core: &mut Core| {
        let then = core.now() + TimeSpan::from_secs(12);
        let Some(Then::Rest { addon, run, until }) = core.times.take(then) else {
            panic!("nothing is due")
        };
        core.rest(&addon, run, until);
    };

    core.wake("bad", a_letter());
    until_quiet(core);
    core.wake("bad", a_letter());
    until_quiet(core);
    assert!(runs(core));
    core.wake("bad", a_letter());
    after_a_while(core);
    assert!(runs(core), "a letter is on its way");
    assert_eq!(core.times.wait(core.now()), None, "one time for all of them");

    until_quiet(core);
    after_a_while(core);
    assert!(!runs(core));
}

/// Regression: what the user had half typed on a page was gone when they came back a minute later,
/// since the `State` of an add-on goes when it rests.
#[test]
fn what_the_user_did_keeps_an_add_on_while_a_window_is_open() {
    let mut stage = with_one("used", module::page(), &module::showing(1, ""));
    let Stage { core, arrived, pipe, .. } = &mut stage;
    core.parts.rests_after = RESTS_AFTER;
    core.switch("bad", true);
    let (_app, _notices) = window(core, arrived, pipe);
    let window = *core.clients.keys().next().unwrap();
    // Shows its page, where something happens, and leaves it: which start that was.
    let visit = |core: &mut Core, cause: Cause| {
        let (view, about) = (ViewId(1), About::None);
        let (addon, contribution) = ("bad".to_owned(), "page".to_owned());
        core.told(window, ToHost::Show { view, addon, contribution, about });
        let run = core.addons["bad"].up.as_ref().unwrap().run;
        let (revision, value) = (run << 32 | 1, Value::None);
        core.told(window, ToHost::Act { view, revision, action: 0, value, cause });
        core.told(window, ToHost::Hide(view));
        run
    };
    // It has read all its letters, and nothing comes for an hour: the start that is still there.
    let an_hour_later = |core: &mut Core| {
        let up = core.addons["bad"].up.as_ref().unwrap();
        let (run, is_last) = (up.run, |letter: &u64| up.mail.is_quiet_since(*letter));
        let last = (0..100).find(is_last).unwrap();
        core.rest_later("bad", run, last);
        let then = core.now() + TimeSpan::from_secs(3600);
        while let Some(due) = core.times.take(then) {
            if let Then::Rest { addon, run, until } = due {
                core.rest(&addon, run, until);
            }
        }
        core.addons["bad"].up.as_ref().map(|up| up.run)
    };

    for (cause, why) in [
        (Cause::Page, "a clock ran on its page, and nobody did anything"),
        (Cause::Arrival, "its page loaded a list as the user came, and they only looked"),
    ] {
        visit(core, cause);
        assert_eq!(an_hour_later(core), None, "{why}");
        while !core.leaving.is_empty() {
            core.take(arrived.recv().unwrap());
        }
    }

    let used = visit(core, Cause::User);
    assert!(!core.needs_clips(), "it is awake for its `State` alone");
    assert_eq!(an_hour_later(core), Some(used));

    core.gone(window);
    assert_eq!(an_hour_later(core), None, "nobody comes back to it");
}

/// Regression: a storage works in the background, so with one switched on some add-on was always awake,
/// and the list of all clips stayed for as long as the host ran once somebody had looked at it.
#[test]
fn the_list_of_all_clips_goes_although_a_storage_runs_on() {
    let setup = Setup { works_in_background: true, ..module::page() };
    let mut stage = with_one("clips-rest", setup, &module::showing(1, ""));
    let core = &mut stage.core;
    core.parts.rests_after = RESTS_AFTER;
    core.switch("bad", true);
    assert!(core.addons["bad"].up.is_some());
    let library = core.parts.shared.library.clone();
    library.clips();

    let (client, about) = (None, About::None);
    let (addon, contribution) = ("bad".to_owned(), "page".to_owned());
    core.views.insert(ViewId(7), Open { client, addon, contribution, about });
    core.let_clips_rest_later();
    assert_eq!(core.times.wait(core.now()), None, "its page is open");

    core.views.clear();
    core.let_clips_rest_later();
    let then = core.now() + TimeSpan::from_secs(12);
    assert!(matches!(core.times.take(then), Some(Then::RestClips)));
    core.let_clips_rest();
    let (done, is_done) = channel();
    core.parts.librarian.after(move || done.send(()).unwrap());
    is_done.recv().unwrap();
    assert!(library.known().is_none());
    assert!(core.addons["bad"].up.is_some(), "it runs on");
}

/// The code of an add-on is looked up once for a package that was read.
#[test]
fn the_next_start_has_its_code_already() {
    let stage = with_one("kept-code", module::page(), &module::showing(1, ""));
    let (core, own) = (&stage.core, &stage.own);
    let folder = own.paths.user_packages_dir().join("bad");
    let load = || core.parts.shared.codes.load(&core.addons["bad"].code, ("bad", &folder, false));
    load().unwrap();
    let _held = alone(&folder.join(CODE_FILE));
    load().unwrap();
}

/// Regression: the code of a start that was still loading when its package was replaced came after
/// that, and every later start ran the old code under the new package. By the file's length and
/// time nobody could tell.
#[test]
fn a_late_load_of_a_package_that_was_replaced_is_nobody_elses_code() {
    let mut stage = with_one("late-code", module::page(), &module::showing(1, ""));
    let Stage { core, own, .. } = &mut stage;
    let folder = own.paths.user_packages_dir().join("bad");
    let module = folder.join(CODE_FILE);
    let load =
        |core: &Core, kept: &Kept| core.parts.shared.codes.load(kept, ("bad", &folder, false));
    let code = load(core, &Kept::new()).unwrap();
    let of_the_start = Arc::clone(&core.addons["bad"].code);

    let about = fs::metadata(&module).unwrap();
    fs::write(&module, vec![0; usize::try_from(about.len()).unwrap()]).unwrap();
    let file = OpenOptions::new().write(true).open(&module).unwrap();
    file.set_modified(about.modified().unwrap()).unwrap();
    drop(file);
    core.reload("bad");
    assert!(of_the_start.set(code).is_ok(), "only now it has loaded");

    assert!(load(core, &core.addons["bad"].code).is_err(), "the new package has no code at all");
}

/// Regression: a package that was replaced while its code was compiled had the code of the new version
/// under the name of the old one's bytes, and whoever went back to those ran the new one.
#[test]
fn the_code_in_the_cache_is_of_the_bytes_that_name_it() {
    let own = Scratch::new("late-compiler");
    let (file, cache) =
        (own.paths.local_dir().join(CODE_FILE), own.paths.local_dir().join("cache"));
    let first = module::showing(1, "");
    fs::write(&file, &first).unwrap();
    let codes = Codes::new(Engine::new().unwrap(), cache.clone(), Box::new(Late(file.clone())));
    let package = ("bad", own.paths.local_dir(), false);
    codes.load(&Kept::new(), package).unwrap();
    assert_ne!(fs::read(&file).unwrap(), first, "it was replaced meanwhile");

    let made = fs::read_dir(&cache).unwrap().map(|file| fs::read(file.unwrap().path()).unwrap());
    assert!(made.eq([Engine::new().unwrap().compile(&first).unwrap()]));
}

/// Regression: the code of an add-on that was switched off stayed until the host ended, and its
/// file with it; and its thread said that it had ended while it still had both, so the files of one
/// that was removed did not go.
#[test]
fn an_add_on_that_is_off_keeps_no_code() {
    let setup = Setup { works_in_background: true, ..Setup::default() };
    let mut stage = with_one("off-code", setup, &module::showing(1, ""));
    let Stage { core, arrived, .. } = &mut stage;
    core.switch("bad", true);
    arrived.iter().find(|event| matches!(event, Event::Began { .. })).unwrap();
    let code = Arc::downgrade(&core.addons["bad"].code);
    assert!(code.upgrade().is_some_and(|code| code.get().is_some()));

    let _held = after::hold();
    core.switch("bad", false);
    arrived.iter().find(|event| matches!(event, Event::Ended { .. })).unwrap();
    assert!(code.upgrade().is_none());
    assert!(core.addons["bad"].code.get().is_none());
}

/// Regression: a switch or a permission the disk did not keep looked as if it had been: every other
/// program went on with the old one, and so did the host after its next start.
#[test]
fn a_choice_that_is_not_kept_is_told_and_only_what_the_user_took_back_holds() {
    let setup = Setup { works_in_background: true, ..Setup::default() };
    let mut stage = with_one("not-kept", setup, &module::showing(1, ""));
    let Stage { core, arrived, pipe, own, .. } = &mut stage;
    let (_app, notices) = window(core, arrived, pipe);
    let file = own.paths.addon_choices_file();
    let fails = |core: &mut Core, does: &dyn Fn(&mut Core)| {
        let _none = fs::remove_file(&file);
        fs::create_dir_all(&file).unwrap();
        does(core);
        core.tell();
        fs::remove_dir(&file).unwrap();
        let failed = |notice: &FromHost| matches!(notice, FromHost::Failed { .. });
        notices.iter().find(failed).unwrap();
        // How it stands comes after the reason.
        let stands = notices.iter().find_map(|notice| match notice {
            FromHost::Stand(mut own) => own.pop(),
            _ => None,
        });
        stands.unwrap()
    };
    assert!(!fails(core, &|core| core.switch("bad", true)).is_on);
    assert!(core.addons["bad"].up.is_none());
    core.switch("bad", true);
    core.tell();
    assert!(!fails(core, &|core| core.switch("bad", false)).is_on, "it holds until the end");
    assert!(core.addons["bad"].up.is_none());

    let refused = |core: &Core| core.addons["bad"].refused.read().unwrap().clone();
    let clips = || Permission::ChangeClips;
    let stands = fails(core, &|core| core.allow("bad", clips(), false));
    assert_eq!((stands.refused, refused(core)), (vec![clips()], vec![clips()]), "at once");
    let stands = fails(core, &|core| core.allow("bad", clips(), true));
    assert_eq!((stands.refused, refused(core)), (vec![clips()], vec![clips()]), "until it is kept");
    core.allow("bad", clips(), true);
    assert_eq!(refused(core), []);
}

/// Regression: a view that was drawn again after a permission was taken back reached a window
/// before the word that it was.
#[test]
fn a_window_hears_how_an_add_on_stands_before_what_it_shows_then() {
    let code = module::showing(1, "");
    let mut stage = with_one("stand-first", module::page(), &code);
    let Stage { core, arrived, pipe, .. } = &mut stage;
    let (app, notices) = window(core, arrived, pipe);
    core.switch("bad", true);
    core.tell();
    let (contribution, about) = ("page".to_owned(), About::None);
    app.send(&ToHost::Show { view: ViewId(1), addon: "bad".to_owned(), contribution, about })
        .unwrap();
    core.take(arrived.recv().unwrap());
    notices.iter().find(|notice| matches!(notice, FromHost::Shown { .. })).unwrap();

    // The core is not done with this turn when the view is drawn again.
    core.allow("bad", Permission::ChangeClips, false);
    let first = notices.iter().find_map(|notice| match notice {
        FromHost::Stand(stands) => Some(Some(stands)),
        FromHost::Shown { .. } => Some(None),
        _ => None,
    });
    let stands = first.flatten().expect("the view comes after how it stands");
    assert_eq!(stands[0].refused, [Permission::ChangeClips]);
    notices.iter().find(|notice| matches!(notice, FromHost::Shown { .. })).unwrap();
}

/// What an add-on says when it hears of a clip.
fn heard() -> Vec<FromAddon> {
    vec![FromAddon::Cancel(Ticket(9))]
}

/// What a test of a saved clip looks at, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Heard,
    Told,
    Ended,
}

/// A host with one add-on that listens to clips, does what `it` says when it hears of one and
/// answers with [`heard`]; and a clip that lies there.
struct Listens {
    host: Stage,
    clip: ClipId,
    video: PathBuf,
    recorder: (HostClient, Receiver<FromHost>),
}

impl Listens {
    fn new(name: &str, it: &str) -> Self {
        Self::with_compiler(name, it, Box::new(Here))
    }

    fn with_compiler(name: &str, it: &str, compiler: Box<dyn Compile>) -> Self {
        let setup = Setup { listens: vec![topic::CLIP_SAVED.to_owned()], ..Setup::default() };
        let code = module::Module::new(setup.clone()).on("Event", it, heard()).made();
        let mut host = with_own(name, setup, &code, (compiler, Seams::default()));
        let Stage { core, arrived, pipe, own, .. } = &mut host;
        let video = own.paths.clips_dir().join("one.mp4");
        fs::write(video.with_extension("json"), include_str!("../../tests/clip.json")).unwrap();
        fs::write(&video, [7]).unwrap();
        let clip = ClipId(0x0a1b_2c3d_4e5f_4a6b_8c7d_9e0f_1a2b_3c4d);
        let recorder = line(core, arrived, pipe, Who::Recorder);
        core.switch("bad", true);
        Self { host, clip, video, recorder }
    }

    /// The recorder says that it wrote the clip.
    fn is_saved(&mut self) {
        let recorder = *self.host.core.clients.keys().next().unwrap();
        self.host.core.saved(recorder, self.clip, self.video.clone());
    }

    /// What happens before `is_it`, which the core has not taken.
    fn before(&mut self, is_it: impl Fn(&Event) -> bool) -> (Vec<Seen>, Event) {
        let mut seen = Vec::new();
        loop {
            let event = self.host.arrived.recv().unwrap();
            if is_it(&event) {
                return (seen, event);
            }
            seen.extend(match &event {
                Event::Told(_) => Some(Seen::Told),
                Event::Ended { .. } => Some(Seen::Ended),
                Event::Said { said, .. } if *said == heard() => Some(Seen::Heard),
                _ => None,
            });
            self.host.core.take(event);
        }
    }

    /// What happens until the add-on is done with everything it was told so far.
    fn until_done(&mut self) -> Vec<Seen> {
        self.host.core.wake("bad", Letter::Message(ToAddon::Changed(Changed::Settings)));
        let mail = Arc::clone(&self.host.core.addons["bad"].up.as_ref().unwrap().mail);
        let is_done = |event: &Event| matches!(event, Event::Quiet { until, .. } if mail.is_quiet_since(*until));
        self.before(is_done).0
    }

    /// How often the recorder heard that everybody was told.
    fn answers(&self) -> usize {
        let notices = &self.recorder.1;
        // The word after them says that it has read them.
        self.host.core.to_recorder(&FromHost::Release("none".to_owned()));
        let before = notices.iter().take_while(|own| !matches!(own, FromHost::Release(_)));
        before.filter(|own| *own == FromHost::Took(self.clip)).count()
    }
}

/// A recorder whose line ended says a clip again, also while the first word is on its way. It has its
/// answer each time it says one that was told, and add-ons hear of the clip once.
#[test]
fn a_clip_the_recorder_says_twice_is_told_once() {
    let mut stage = Listens::new("saved-twice", "");
    stage.is_saved();
    stage.is_saved();
    let (before, told) = stage.before(|event| matches!(event, Event::Told(_)));
    assert_eq!((before, stage.answers()), (vec![Seen::Heard], 0));
    stage.host.core.take(told);
    assert_eq!(stage.answers(), 1);
    stage.is_saved();
    assert_eq!(stage.answers(), 1, "at once");
    assert_eq!(stage.until_done(), []);
}

/// Regression: the recorder heard that everybody was told of its clip once the word lay in the
/// mailboxes. A host that ended before an add-on had read its own took the clip along, and no other
/// host was told of it.
#[test]
fn a_clip_counts_as_told_once_its_listener_has_run() {
    let mut stage = Listens::new("told-late", "");
    // The first start does not get at its code.
    let held = alone(&stage.host.own.paths.user_packages_dir().join("bad").join(CODE_FILE));
    stage.is_saved();
    let (before, ended) = stage.before(|event| matches!(event, Event::Ended { .. }));
    assert_eq!((before, stage.answers()), (vec![], 0), "it waits for the next start");
    drop(held);
    stage.host.core.take(ended);
    let (before, _told) = stage.before(|event| matches!(event, Event::Told(_)));
    assert_eq!(before, [Seen::Heard]);
}

/// Regression: a package that was read anew, or came in a new version, took what the one before it had
/// not heard yet along, and the recorder heard that everybody was told of its clip.
#[test]
fn what_an_add_on_did_not_hear_the_one_in_its_place_does() {
    let ((lets_go, first), (begins, has_begun)) = (channel(), channel());
    let slow = Box::new(Slow(Mutex::new(Some((begins, first)))));
    let mut stage = Listens::with_compiler("told-replaced", "", slow);
    stage.is_saved();
    while stage.host.core.addons["bad"].up.is_none() {
        let event = stage.host.arrived.recv().unwrap();
        stage.host.core.take(event);
    }
    // The first one waits for its code, and not the one in its place.
    has_begun.recv().unwrap();
    stage.host.core.reload("bad");
    let (before, _told) = stage.before(|event| matches!(event, Event::Told(_)));
    assert_eq!((before, stage.answers()), (vec![Seen::Heard], 0));
    drop(lets_go);

    // Off is off: nobody is left who has it to hear.
    let mut stage = Listens::new("told-off", "");
    let held = alone(&stage.host.own.paths.user_packages_dir().join("bad").join(CODE_FILE));
    stage.is_saved();
    let (_, ended) = stage.before(|event| matches!(event, Event::Ended { .. }));
    stage.host.core.switch("bad", false);
    drop((held, ended));
    let (before, _told) = stage.before(|event| matches!(event, Event::Told(_)));
    assert_eq!(before, []);
}

/// One that ends on a clip has heard of it: the recorder does not wait for it, and its next start is
/// not told again.
#[test]
fn a_listener_that_ends_on_a_clip_was_told_of_it() {
    let mut stage = Listens::new("told-trap", "unreachable");
    stage.is_saved();
    let (before, ended) = stage.before(|event| matches!(event, Event::Ended { .. }));
    assert_eq!((before, stage.answers()), (vec![Seen::Told], 1));
    stage.host.core.take(ended);
    assert_eq!(stage.until_done(), []);
}

/// Regression: what the user took back was refused only once it was written down, and a slow disk
/// gave a running add-on that long.
#[test]
fn what_the_user_takes_back_is_refused_before_the_disk_hears_of_it() {
    let wish = Wish { permission: Permission::Input, reason: "for the test".to_owned() };
    let setup = Setup { works_in_background: true, permissions: vec![wish], ..Setup::default() };
    let mut stage = with_one("refused-first", setup, &module::showing(1, ""));
    let Stage { core, .. } = &mut stage;
    core.switch("bad", true);
    let own = &core.addons["bad"];
    let gate = (Arc::clone(&own.package), Arc::clone(&own.refused), Arc::clone(&own.keep));
    let may_ask = move || {
        let refused = gate.1.read().unwrap();
        permission::may_ask(&gate.0, &refused, &gate.2, &Question::AboutInput(ClipId(1)))
    };
    let may_ask = Rc::new(may_ask);
    let in_the_write = |core: &mut Core, is_allowed| {
        let (then, own) = (Rc::new(Cell::new(None)), Rc::clone(&may_ask));
        let said = Rc::clone(&then);
        seam::at_the_next_write(move || said.set(Some(own())));
        core.allow("bad", Permission::Input, is_allowed);
        (then.get(), may_ask())
    };
    assert!(may_ask());
    assert_eq!(in_the_write(core, false), (Some(false), false));
    assert_eq!(in_the_write(core, true), (Some(false), true), "given once it is kept");

    let life = Arc::clone(&core.addons["bad"].up.as_ref().unwrap().life);
    let lives = Rc::new(Cell::new(None));
    let said = Rc::clone(&lives);
    seam::at_the_next_write(move || said.set(Some(life.while_living(|| ()).is_some())));
    core.switch("bad", false);
    assert_eq!(lives.get(), Some(false), "off at once");
}

/// Regression: a storage that was switched off and on again counted as up by the word of the engine
/// that was just ending: the app looked for it at a pipe nobody had, and that engine's last word
/// then took the new one's away.
#[test]
fn a_storage_that_starts_again_is_up_by_the_word_of_its_new_engine_alone() {
    let named = format!("-inner-{}", std::process::id());
    let storages = Storages {
        clock: Arc::new(ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1))),
        pacing: Pacing::real(),
        recorder_pipe: format!(r"\\.\pipe\Backspin.test.host.recorder{named}"),
        named,
        ..Storages::of_user(PathBuf::from("no recorder here")).unwrap()
    };
    let seams = Seams { storages: Some(storages), ..Seams::default() };
    let wish = Wish { permission: Permission::Storage, reason: "for the test".to_owned() };
    let setup = Setup {
        permissions: vec![wish],
        contributions: vec![Contribution::new("storage", Place::Storage, "NAS")],
        works_in_background: true,
        storage: STORAGE,
        ..Setup::default()
    };
    // A folder that is not there: nothing goes anywhere.
    let folder = Folder { path: "no folder".to_owned(), ..Folder::default() };
    let content = Blob(encode(&Content::Storage(Box::new(Storage::new("NAS", folder)))));
    let shown = FromAddon::Shown { view: ViewId(module::ASKED), revision: 1, content };
    let code = module::Module::new(setup.clone()).on("Show", "", vec![shown]).made();
    let mut stage = with_own("storage", setup, &code, (Box::new(Here), seams));
    let Stage { core, arrived, .. } = &mut stage;

    let is_up = |core: &Core| core.stores_as("bad").is_some();
    let start_in = |event: &Event| match event {
        Event::Stored { start, .. } => Some(*start),
        _ => None,
    };
    core.switch("bad", true);
    assert!(core.works("bad"));
    let mut first = None;
    while !is_up(core) {
        let event = arrived.recv().unwrap();
        first = start_in(&event);
        core.take(event);
    }
    let first = first.unwrap();
    let late = |is_up| Event::Stored { addon: "bad".to_owned(), start: first, is_up };
    core.switch("bad", false);
    assert!(!is_up(core));

    // The engine's thread is slow: the add-on said its place again before the last words come.
    core.switch("bad", true);
    let mut waiting = Vec::new();
    let mut is_declared = false;
    while !is_declared {
        let event = arrived.recv().unwrap();
        is_declared = matches!(event, Event::Declared { .. });
        if start_in(&event).is_some() {
            waiting.push(event);
        } else {
            core.take(event);
        }
    }
    assert!(!is_up(core), "its engine said nothing yet");
    core.take(late(true));
    assert!(!is_up(core), "that was the one before");

    let mut events = waiting.into_iter().chain(arrived.iter());
    let next = events.find(|event| start_in(event).is_some_and(|start| start != first));
    core.take(next.unwrap());
    assert!(is_up(core));
    core.take(late(false));
    assert!(is_up(core), "the end of the one before is not its own");
}

/// The recorder has a line for such an add-on as long as it runs. Without it and without a window
/// the user has quit Backspin, and a host that stayed would run until the PC is turned off.
#[test]
fn an_add_on_that_works_in_the_background_holds_no_host_that_nobody_uses() {
    let setup = Setup { works_in_background: true, ..Setup::default() };
    let mut stage = with_one("nobody", setup, &module::showing(1, ""));
    let Stage { core, arrived, pipe, .. } = &mut stage;
    let app = HostClient::connect(pipe, |_| {}).unwrap();
    app.send(&ToHost::Hello { who: Who::App, contract: CONTRACT, speaks: SPEAKS }).unwrap();
    app.send(&ToHost::Switch { addon: "bad".to_owned(), is_on: true }).unwrap();
    while !core.works("bad") {
        core.take(arrived.recv().unwrap());
    }
    core.leave();
    assert!(!core.is_over, "the app is there");
    drop(app);
    while !core.clients.is_empty() {
        core.take(arrived.recv().unwrap());
    }
    core.leave();
    assert!(core.is_over);
}

#[test]
fn the_app_hears_why_an_add_on_stopped_before_its_next_start_is_up_and_shows_something() {
    let code = module::showing(1, "unreachable");
    let mut stage = with_one("told-first", module::page(), &code);
    let Stage { core, arrived, pipe, .. } = &mut stage;
    let mut takes_until = |is_it: fn(&Event) -> bool| {
        loop {
            let event = arrived.recv().unwrap();
            let is_last = is_it(&event);
            core.take(event);
            if is_last {
                return;
            }
        }
    };

    let (seen, notices) = channel();
    let app = HostClient::connect(pipe, move |event| {
        if let PipeEvent::Notice(notice) = event {
            let _over = seen.send(notice);
        }
    });
    let app = app.unwrap();
    let (addon, view) = ("bad".to_owned(), ViewId(1));
    app.send(&ToHost::Hello { who: Who::App, contract: CONTRACT, speaks: SPEAKS }).unwrap();
    app.send(&ToHost::Switch { addon: addon.clone(), is_on: true }).unwrap();
    let (contribution, about) = ("page".to_owned(), About::None);
    app.send(&ToHost::Show { view, addon, contribution, about }).unwrap();
    takes_until(|event| matches!(event, Event::Began { .. }));
    let revision = notices.iter().find_map(|notice| match notice {
        FromHost::Shown { revision, .. } => Some(revision),
        _ => None,
    });
    let revision = revision.unwrap();
    app.send(&ToHost::Act { view, revision, action: 0, value: Value::None, cause: Cause::User })
        .unwrap();

    // The next start is up before the core is done with the end of this one.
    takes_until(|event| matches!(event, Event::Ended { .. }));
    takes_until(|event| matches!(event, Event::Began { .. }));
    core.tell();

    notices.iter().find(|notice| *notice == FromHost::Resting(view)).unwrap();
    let next = notices.recv().unwrap();
    let FromHost::Stand(addons) = next else { panic!("{next:?} came first") };
    let condition = &addons[0].condition;
    assert!(matches!(condition, Condition::Stopped(why) if why.contains("unreachable")));
}

/// Regression: what the user picked was dropped without a word where its add-on was paused or had
/// been replaced since they read it, and a replaced one ran something else under the old words.
#[test]
fn a_pick_goes_to_the_package_that_was_read_or_its_window_hears_that_it_is_gone() {
    let mut stage = with_one("stale-pick", module::page(), &module::showing(1, ""));
    let Stage { core, arrived, pipe, .. } = &mut stage;
    let (_app, notices) = window(core, arrived, pipe);
    let client = *core.clients.keys().next().unwrap();
    core.switch("bad", true);
    let stamp = core.addons["bad"].found.stamp;
    let runs = |core: &mut Core, stamp: u64| {
        let (addon, contribution) = ("bad".to_owned(), "page".to_owned());
        core.told(client, ToHost::Run(Whose { addon, stamp, contribution, ..Whose::default() }));
    };
    let is_gone = || {
        let failed =
            |notice: &FromHost| matches!(notice, FromHost::Failed { what, .. } if what == "pick");
        notices.iter().find(failed).is_some()
    };
    runs(core, stamp + 1);
    assert!(core.addons["bad"].up.is_none(), "it is not even started for it");
    assert!(is_gone());

    runs(core, stamp);
    let run = core.addons["bad"].up.as_ref().expect("it runs").run;
    let (view, about) = (ViewId(1), About::None);
    let (addon, contribution) = ("bad".to_owned(), "page".to_owned());
    core.told(client, ToHost::Show { view, addon, contribution, about });
    let value = Value::None;
    let act =
        |revision, cause| ToHost::Act { view, revision, action: 0, value: value.clone(), cause };
    // The start before this one drew it, and starts are counted above an add-on's own revisions.
    core.told(client, act((run - 1) << 32 | 1, Cause::User));
    assert!(is_gone());

    core.addons.get_mut("bad").unwrap().found.stamp += 1;
    core.close("bad");
    core.addons.get_mut("bad").unwrap().condition = Condition::Paused("it broke".to_owned());
    core.told(client, act(run << 32 | 1, Cause::Page));
    runs(core, stamp + 1);
    assert!(core.addons["bad"].up.is_none());
    assert!(is_gone(), "a paused one says so too");
    core.switch("bad", false);
    core.tell();
    let picks = notices.try_iter().filter(|own| matches!(own, FromHost::Failed { .. }));
    assert_eq!(picks.count(), 0, "a pointer that only passed over it picked nothing");
}

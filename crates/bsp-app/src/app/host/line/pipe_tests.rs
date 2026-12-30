//! The app's line against a host's pipe in this process. Every step waits for a message, none for a
//! time.

use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use backspin_contract::Blob;
use backspin_contract::link::{AddonState, JobState};
use backspin_contract::op::Op;
use bsp_ipc::{ClientId, HostServer};
use ui_view::Places;

use super::*;

/// More than one frame takes.
const MANY: usize = 300;
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// The app's end, and what woke it.
struct Stage {
    name: String,
    pipe: Rc<Pipe>,
    woken: Receiver<()>,
}

impl Stage {
    /// No host can be started.
    fn new() -> Self {
        Self::starting(|_| Err(io::ErrorKind::NotFound.into()))
    }

    /// `start` starts a host at the pipe it is given.
    fn starting(start: impl Fn(&str) -> io::Result<()> + Send + 'static) -> Self {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!(r"\\.\pipe\bsp-app-host-test.{}.{number}", std::process::id());
        let (wakes, woken) = mpsc::channel();
        let wake = Arc::new(move || {
            let _over = wakes.send(());
        });
        let its = name.clone();
        let pipe = Rc::new(Pipe::new(name.clone(), Box::new(move || start(&its)), wake));
        Self { name, pipe, woken }
    }

    /// Waits until the line stands as `is_it` says; each change of it wakes the app.
    fn until(&self, is_it: impl Fn(&State) -> bool) {
        while !is_it(&self.pipe.state()) {
            self.woken.recv().unwrap();
        }
    }

    /// The line is up to a host that heard Hello.
    fn up(&self) -> Host {
        let (server, commands) = serve(&self.name);
        self.pipe.start();
        let (client, hello) = commands.recv().unwrap();
        assert!(matches!(hello, ToHost::Hello { who: Who::App, .. }));
        self.until(|state| matches!(state, State::Up(_)));
        Host { server, client, commands }
    }

    /// A frame takes `message`, the next there is; each that comes wakes the app.
    fn takes(&self, message: &FromHost) {
        loop {
            if let Some(taken) = self.pipe.receive() {
                assert_eq!(taken, *message);
                return;
            }
            self.woken.recv().unwrap();
        }
    }

    /// The host is gone, and the line knows.
    fn lose(&self, host: Host) {
        drop(host);
        self.until(|state| matches!(state, State::Down(_)));
    }
}

/// A host at the pipe `name`, and what it hears.
fn serve(name: &str) -> (HostServer, Receiver<(ClientId, ToHost)>) {
    let (heard, commands) = mpsc::channel();
    let takes = move |client, command| {
        let _over = heard.send((client, command));
    };
    (HostServer::start(name, takes).unwrap(), commands)
}

struct Host {
    server: HostServer,
    client: ClientId,
    commands: Receiver<(ClientId, ToHost)>,
}

impl Host {
    fn say(&self, message: &FromHost) {
        self.server.send(self.client, message).unwrap();
    }
}

fn question(ask: u64) -> FromHost {
    let op = Op::Confirm {
        title: "Delete the film?".to_owned(),
        text: String::new(),
        yes: "Delete".to_owned(),
        is_danger: true,
    };
    FromHost::Ask { ask, addon: "highlights".to_owned(), op }
}

/// Regression: what waited behind one frame's worth of messages was taken after the line was given
/// up, and a job and a question of a host that was gone stood in the app for good.
#[test]
fn nothing_a_lost_host_said_comes_after_it_was_forgotten() {
    let stage = Stage::new();
    let places = Places::new(Box::new(Own(Rc::clone(&stage.pipe))), Box::new(NothingKept));
    let host = stage.up();
    while stage.woken.try_recv().is_ok() {}
    let job = JobState { id: 1, addon: "highlights".to_owned(), ..JobState::default() };
    for _ in 0..MANY {
        host.say(&FromHost::Addons(vec![AddonState::default()]));
    }
    host.say(&FromHost::Jobs(vec![job]));
    host.say(&question(1));
    // Each of them wakes the app once it waits there.
    for _ in 0..MANY + 2 {
        stage.woken.recv().unwrap();
    }

    places.begin_frame();
    stage.lose(host);
    places.forget_host();
    for _ in 0..3 {
        places.begin_frame();
    }
    assert!(places.jobs().is_empty(), "the job of a host that is gone");
    assert!(places.take_asked().is_empty(), "its question");
}

/// Regression: what came was held against the line there was before the old notices were passed
/// over, so the Welcome of a host that connected meanwhile was thrown away with them.
#[test]
fn a_new_hosts_welcome_comes_through_while_the_old_notices_are_passed_over() {
    let line = AtomicU64::new(NO_LINE);
    let welcome = || FromHost::Welcome { contract: CONTRACT, addons: Vec::new() };
    let old = (0..3).map(|_| Said { line: 1, message: welcome() });
    let connects = std::iter::from_fn(|| {
        line.store(2, Ordering::Release);
        None
    });
    let new = [welcome(), FromHost::Jobs(Vec::new())].map(|message| Said { line: 2, message });
    let mut said = old.chain(connects).chain(new);
    let mut taken = || next(&mut said, &line).map(|said| said.message);
    assert_eq!(taken(), Some(welcome()));
    assert_eq!(taken(), Some(FromHost::Jobs(Vec::new())), "there was one");
}

/// Each host numbers its questions from the start, so an answer meant for the one before would
/// answer another question: also one given while the new host is there already and the app has not
/// taken a word of it.
#[test]
fn an_answer_reaches_only_the_host_that_asked() {
    let answer = |by: &str| ToHost::Answer { ask: 1, result: Ok(Blob(by.as_bytes().to_vec())) };
    let stage = Stage::new();
    let first = stage.up();
    first.say(&question(1));
    stage.takes(&question(1));
    stage.lose(first);

    let second = stage.up();
    stage.pipe.send(answer("to the first"));
    second.say(&question(1));
    stage.takes(&question(1));
    stage.pipe.send(answer("to the second"));
    assert_eq!(second.commands.recv().unwrap().1, answer("to the second"));
}

/// Regression: whoever closed the app and opened it again at once could meet the old host on its
/// way out, and every add-on stood there as ended until the user started it again. The next host is
/// started at once; one that was started for this line and dies young is not followed by another.
#[test]
fn a_host_on_its_way_out_is_followed_by_the_next_one_at_once() {
    let (starts, started) = mpsc::channel();
    let stage = Stage::starting(move |name| {
        let _over = starts.send(serve(name));
        Ok(())
    });
    drop(stage.up());

    let (next, commands) = started.recv().unwrap();
    assert!(matches!(commands.recv().unwrap().1, ToHost::Hello { who: Who::App, .. }));
    stage.until(|state| matches!(state, State::Up(_)));

    drop(next);
    stage.until(|state| matches!(state, State::Down(_)));
    assert!(started.try_recv().is_err(), "a second one was started");
}

/// Regression: a host ended just when the app let go of it and needed the next one at once. The word
/// of that end came after the new line was there and took it down, with what was said on it.
#[test]
fn the_late_end_of_a_line_leaves_the_next_one_alone() {
    let stage = Stage::new();
    let first = stage.up();
    stage.pipe.rest();
    stage.until(|state| matches!(state, State::Quiet));
    stage.pipe.to.send(Do::Ended(1, "a late word".to_owned())).unwrap();
    drop(first);

    let second = stage.up();
    stage.pipe.to.send(Do::Ended(1, "a later one".to_owned())).unwrap();
    stage.pipe.send(ToHost::Day);
    assert_eq!(second.commands.recv().unwrap().1, ToHost::Day);
    assert!(matches!(stage.pipe.state(), State::Up(2)));
}

/// The line for the places and the test.
struct Own(Rc<Pipe>);

impl Link for Own {
    fn send(&self, message: ToHost) {
        self.0.send(message);
    }

    fn receive(&self) -> Option<FromHost> {
        self.0.receive()
    }
}

/// A host that takes its time does not make the app grow.
#[test]
fn what_waits_for_a_host_has_an_end() {
    let mut waiting = Waiting::default();
    for ask in 0..10_000 {
        waiting.add(ToHost::ClipsChanged(vec![backspin_contract::clip::ClipId(ask)]));
        waiting.add(ToHost::Answer { ask: 1, result: Ok(Blob::default()) });
    }
    assert_eq!(waiting.0, [ToHost::ClipsChanged(Vec::new())], "any clip may have changed");
    for _ in 0..10_000 {
        waiting.add(ToHost::Reload { addon: "matches".to_owned() });
    }
    assert_eq!(waiting.0.len(), MOST_WAITING);
}

struct NothingKept;

impl ui_view::Kept for NothingKept {
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn keep(&self, _: &str, _: &[u8]) {}
}

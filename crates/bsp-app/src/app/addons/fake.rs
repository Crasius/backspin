//! Stand-ins for the tests: an add-on in memory behind [`FakeDial`] (the link without a pipe), a
//! data pipe server over bytes in memory ([`serve_track`]), and a view runner that answers
//! frame-ins with a paint list of one mesh per anchor ([`FakeView`]). The cloud walkthroughs use
//! them instead of a real add-on.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use ui_theme::test_support::wait::Wake;

use bsp_addon::block::{BLOCK, BLOCK_LEN, BlockStatus};
use bsp_addon::frame::{self, FrameIn};
use bsp_addon::manifest::Manifest;
use bsp_addon::message::{Action, ClipOffer, FromAddon, ToAddon};
use bsp_addon::paint::{self, FLOATING, Next, Texture, Writer};
use bsp_addon::section::{self, Local};
use bsp_ipc::data;
use bsp_ipc::held::HeldMap;

use super::link::{Addon, Deliver, Dial, Incoming, Wire};
use super::view::Transport;

/// What the add-on in memory answers to a message.
pub type Answer = Arc<dyn Fn(&ToAddon) -> Vec<FromAddon> + Send + Sync>;

/// The answers of a plain add-on: `Welcome` with the given contract and its own id, and nothing
/// else.
pub fn welcome(contract: u32) -> Answer {
    Arc::new(move |message| match message {
        ToAddon::Hello { .. } => {
            vec![FromAddon::Welcome { contract, manifest: Box::new(manifest("cloud-s3")) }]
        }
        _ => Vec::new(),
    })
}

/// The add-on in memory's answer to the menu's ask `ask` of `clips`: one message with the offer
/// `offered` gives each clip, in the order asked; a clip it gives none is left out, as an add-on
/// whose offer for it has not come.
pub fn offers(
    ask: u64,
    clips: &[String],
    offered: impl Fn(&str) -> Option<Vec<Action>>,
) -> Vec<FromAddon> {
    let offer = |clip: &String| Some(ClipOffer { clip: clip.clone(), actions: offered(clip)? });
    vec![FromAddon::Actions { ask, offers: clips.iter().filter_map(offer).collect() }]
}

/// A manifest of `id` with a settings page `settings`.
pub fn manifest(id: &str) -> Manifest {
    serde_json::from_str(&format!(
        r#"{{"id":"{id}","name":"Cloud S3","version":"1.0.0","contract":2,
            "exe":"Backspin S3 Storage.exe","background":true,
            "views":[{{"id":"settings","kind":"page","title":"Cloud S3"}}]}}"#
    ))
    .unwrap()
}

/// The add-on in memory (module doc). Every dial counts; a dial while `down` fails. An
/// `OpenStream` its answers leave open is refused.
pub struct FakeDial {
    pub answer: Answer,
    pub dials: AtomicU32,
    pub down: std::sync::atomic::AtomicBool,
    /// The deliver of the last connection, to end it from the test.
    deliver: Mutex<Option<Arc<Mutex<Deliver>>>>,
    /// Every message the app sent, as its label.
    pub sent: Arc<Mutex<Vec<ToAddon>>>,
    /// The test's wake, told after each dial and each message the app sent (from a link's thread).
    woken: Arc<Mutex<Option<Wake>>>,
}

impl FakeDial {
    pub fn new(answer: Answer) -> Arc<Self> {
        Arc::new(Self {
            answer,
            dials: AtomicU32::new(0),
            down: std::sync::atomic::AtomicBool::new(false),
            deliver: Mutex::new(None),
            sent: Arc::default(),
            woken: Arc::default(),
        })
    }

    /// Wakes the test after each dial and each message the app sends.
    pub fn set_wake(&self, wake: Wake) {
        *self.woken.lock().unwrap_or_else(PoisonError::into_inner) = Some(wake);
    }

    fn woke(&self) {
        let wake = self.woken.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    /// The add-on ends: its connection closes.
    pub fn kill(&self) {
        let deliver = self.deliver.lock().unwrap().take();
        if let Some(deliver) = deliver {
            (deliver.lock().unwrap())(Incoming::Gone("killed".into()));
        }
    }

    /// Pushes `message` as the add-on would.
    pub fn push(&self, message: FromAddon) {
        let deliver = self.deliver.lock().unwrap().clone();
        if let Some(deliver) = deliver {
            (deliver.lock().unwrap())(Incoming::Message(message));
        }
    }

    pub fn sent(&self) -> Vec<ToAddon> {
        self.sent.lock().unwrap().clone()
    }
}

struct FakeWire {
    answer: Answer,
    deliver: Arc<Mutex<Deliver>>,
    sent: Arc<Mutex<Vec<ToAddon>>>,
    woken: Arc<Mutex<Option<Wake>>>,
}

impl Wire for FakeWire {
    fn send(&self, message: &ToAddon) -> Result<(), String> {
        self.sent.lock().unwrap_or_else(PoisonError::into_inner).push(message.clone());
        let mut replies = (self.answer)(message);
        if let (ToAddon::OpenStream { stream, .. }, true) = (message, replies.is_empty()) {
            // As every add-on does: a silent one would leave the opener waiting on a clock that
            // stands.
            let sentence = "This stand-in serves no clip.".to_owned();
            replies.push(FromAddon::StreamFailed { stream: *stream, sentence, retry: false });
        }
        for reply in replies {
            (self.deliver.lock().unwrap_or_else(PoisonError::into_inner))(Incoming::Message(reply));
        }
        let wake = self.woken.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(wake) = wake {
            wake();
        }
        Ok(())
    }
}

impl Dial for FakeDial {
    fn dial(&self, _addon: &Addon, deliver: Deliver) -> Result<Box<dyn Wire>, bsp_i18n::Kept> {
        self.dials.fetch_add(1, Ordering::SeqCst);
        self.woke();
        if self.down.load(Ordering::SeqCst) {
            return Err("It could not be reached.".into());
        }
        let deliver = Arc::new(Mutex::new(deliver));
        *self.deliver.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&deliver));
        Ok(Box::new(FakeWire {
            answer: Arc::clone(&self.answer),
            deliver,
            sent: Arc::clone(&self.sent),
            woken: Arc::clone(&self.woken),
        }))
    }
}

/// How a test's data pipe answers.
#[derive(Clone)]
pub enum Serve {
    Blocks,
    /// Answers each request once this returned, called on the pipe's thread, as a block fetched
    /// from far away.
    After(Arc<dyn Fn() + Send + Sync>),
    /// Reads the first request, calls this and never answers.
    Hang(Arc<dyn Fn() + Send + Sync>),
}

static PIPES: AtomicU64 = AtomicU64::new(0);

/// A fresh data pipe name for this process.
pub fn pipe_name(tag: &str) -> String {
    let n = PIPES.fetch_add(1, Ordering::Relaxed);
    format!(r"\\.\pipe\Backspin-AddonTest.{tag}.{}.{n}", std::process::id())
}

/// Serves `bytes` in blocks on the new data pipe `name` from a thread of its own, until the app
/// closes its end.
pub fn serve_track(name: &str, bytes: Arc<[u8]>, serve: Serve) {
    let pipe = data::listen(name).unwrap();
    std::thread::spawn(move || {
        if data::accept(&pipe).is_err() {
            return;
        }
        let mut pipe = pipe;
        while let Ok(request) = data::read_request(&mut pipe) {
            if let Serve::Hang(asked) = &serve {
                asked();
                // Holds the pipe open and never answers, until the app cancels and closes.
                let mut rest = [0_u8; 1];
                let _closed = std::io::Read::read(&mut pipe, &mut rest);
                return;
            }
            if let Serve::After(come) = &serve {
                come();
            }
            let start = usize::try_from(request.block * BLOCK).unwrap_or(usize::MAX);
            let block = bytes.get(start..).map(|rest| &rest[..rest.len().min(BLOCK_LEN)]);
            let written = match block {
                Some(block) if !block.is_empty() => {
                    data::write_answer(&mut pipe, BlockStatus::Ok, block)
                }
                _ => data::write_answer(&mut pipe, BlockStatus::Refused, b""),
            };
            if written.is_err() {
                return;
            }
        }
    });
}

/// Serves the map of what the add-on holds on the new data pipe `name` from a thread of its own:
/// each request's version goes to `asked`, and the next of `maps` answers it. Ends with either.
pub fn serve_maps(name: &str, asked: Sender<u64>, maps: Receiver<HeldMap>) {
    let mut pipe = data::listen(name).unwrap();
    std::thread::spawn(move || {
        if data::accept(&pipe).is_err() {
            return;
        }
        while let Ok(request) = data::read_request(&mut pipe) {
            if asked.send(request.block).is_err() {
                return;
            }
            let Ok(map) = maps.recv() else { return };
            if data::write_answer(&mut pipe, BlockStatus::Ok, &map.encode()).is_err() {
                return;
            }
        }
    });
}

/// The in-memory transport: the section's two hand-overs in this process.
pub struct InMemory(pub Arc<Local>);

impl Transport for InMemory {
    fn send(&mut self, frame_in: &[u8]) {
        section::write_frame(&*self.0, frame_in);
    }

    fn newest(&self) -> u64 {
        section::newest_paint(&*self.0)
    }

    fn take(&mut self, holds: u64, out: &mut Vec<u8>) -> Option<u64> {
        section::read_paint(&*self.0, holds, out)
    }
}

/// A view that draws one filled rectangle per anchor, counts the button presses it got, keeps
/// the Tab arrivals (`Focus`, forward or not) and hands the keyboard back when told to.
#[derive(Default)]
pub struct FakeView {
    last: u64,
    serial: u64,
    pub presses: u32,
    pub focus: Vec<bool>,
    /// The next list says the focus left, forward or not.
    pub leave: Option<bool>,
    frame: Vec<u8>,
    list: Vec<u8>,
}

impl FakeView {
    /// Answers `frame_in` with a list; `None` when the bytes are no frame-in.
    pub fn answer(&mut self, frame_in: &[u8]) -> Option<&[u8]> {
        let parsed = FrameIn::parse(frame_in).ok()?;
        let answers = parsed.head.number;
        let mut anchors = Vec::new();
        let (presses, focus) = (&mut self.presses, &mut self.focus);
        parsed
            .read(
                |anchor| anchors.push(anchor),
                |_, event| match event {
                    frame::Event::Button { pressed: true, .. } => *presses += 1,
                    frame::Event::Focus { forward } => focus.push(forward),
                    _ => {}
                },
            )
            .ok()?;
        self.serial += 1;
        let flags = match self.leave.take() {
            Some(true) => paint::FOCUS_LEFT_FORWARD,
            Some(false) => paint::FOCUS_LEFT_BACK,
            None => 0,
        };
        let head =
            paint::Head { serial: self.serial, answers, next: Next::Input, cursor: 0, flags };
        self.list.resize(1 << 20, 0);
        let mut writer = Writer::new(&mut self.list, &head, &[]).ok()?;
        if self.serial == 1 {
            let white = [255_u8; 4];
            let texture = Texture {
                serial: 1,
                id: 0,
                kind: Texture::WHOLE,
                at: [0, 0],
                size: [1, 1],
                rgba: &white,
            };
            writer.texture(&texture).ok()?;
        }
        writer.groups().ok()?;
        for anchor in &anchors {
            let size = [anchor.rect[2] - anchor.rect[0], anchor.rect[3] - anchor.rect[1]];
            writer.group(anchor.id, size).ok()?;
            let clip = [0.0, 0.0, size[0], size[1]];
            let bytes = writer.mesh(clip, 0, 4, 6).ok()?;
            let corners = [[0.0, 0.0], [size[0], 0.0], [size[0], size[1]], [0.0, size[1]]];
            let (points, indices) = bytes.split_at_mut(4 * paint::VERTEX);
            for (slot, corner) in
                points.as_chunks_mut::<{ paint::VERTEX }>().0.iter_mut().zip(corners)
            {
                slot[..4].copy_from_slice(&f32::to_le_bytes(corner[0]));
                slot[4..8].copy_from_slice(&f32::to_le_bytes(corner[1]));
                slot[8..16].fill(0);
                slot[16..].copy_from_slice(&[200, 120, 40, 255]);
            }
            for (slot, index) in
                indices.as_chunks_mut::<4>().0.iter_mut().zip([0_u32, 1, 2, 0, 2, 3])
            {
                slot.copy_from_slice(&index.to_le_bytes());
            }
        }
        writer.group(FLOATING, [0.0, 0.0]).ok()?;
        let len = writer.finish("").ok()?;
        self.list.truncate(len);
        Some(&self.list)
    }

    /// Answers the newest frame-in of `local`, if one came since the last; whether it did.
    pub fn run_once(&mut self, local: &Local) -> bool {
        let mut frame = std::mem::take(&mut self.frame);
        let fresh = section::read_frame(local, self.last, &mut frame);
        let answered = fresh.is_some_and(|number| {
            self.last = number;
            let serial = self.serial + 1;
            self.answer(&frame).is_some_and(|list| section::write_paint(local, serial, list))
        });
        self.frame = frame;
        answered
    }
}

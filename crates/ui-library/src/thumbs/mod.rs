//! The cards' pictures in two tiers (the cache table in the crate docs): GPU textures in memory
//! ([`ThumbStore`]) over the JPEG each clip keeps beside its video (`job`), or in `bsp_store`'s
//! disk cache for a clip whose folder takes no file.
//!
//! Each frame the grid asks for the pictures it draws, in drawing order ([`ThumbStore::thumb`]),
//! then for the row below ([`ThumbStore::prefetch`]); [`ThumbStore::dispatch`] hands that list to
//! the workers, replacing the last one, so a picture that scrolled away before its turn is never
//! decoded. At most [`JOBS`] run at once, each takes the first picture still wanted when it starts,
//! and a finished one wakes the UI once. A card keeps its old picture while a sharper one for a
//! new width loads, and the store never lets go of a texture the last frame drew (US-05).
//!
//! A card that shows nothing yet gets two pictures from one job and one read of the file: the
//! blurred stand-in at once, the sharp one behind it.
//!
//! **A picture that failed** is asked for again after the next news of the library: the drive may be back,
//! or whoever held the file has let go of it. Its card says why until the new answer is there. A failure
//! that no card asked about between two news goes, so those kept are of the cards shown since.
//!
//! The clips off screen that have no picture get theirs from `fill`.

mod fill;
mod job;
pub mod key;
#[cfg(test)]
#[path = "measure_tests.rs"]
mod measure_tests;
pub mod stand_in;
#[cfg(test)]
#[path = "store_tests.rs"]
mod store_tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions, Vec2, vec2};
use ui_base::runtime::{Holder, Spawner, TextureMemory};

use self::fill::Fill;
use self::job::{DiskTier, Maker, Request};
pub use self::key::ThumbKey;
use crate::sources::{Sources, Unplayable};

/// Pictures decoding at once: one worker of the two stays free for a scan or a write. Our own.
pub const JOBS: usize = 2;
/// The textures' budget: about 100 cards at 640 px wide (our own number).
pub const MEMORY_BUDGET: usize = 128 * 1024 * 1024;

static THUMBNAILS: Holder = Holder::new("library thumbnails");

/// What a card shows in its picture slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Thumb {
    Ready {
        texture: TextureId,
        size: Vec2,
        /// The stand-in ([`stand_in`]), drawn blurred while the sharp picture loads.
        is_blurred: bool,
    },
    Loading,
    /// The clip cannot play: its card greys out and says why (UW-03).
    Failed(Unplayable),
}

struct Shown {
    key: ThumbKey,
    texture: TextureHandle,
}

/// Why a picture did not come, and how many news there had been then.
struct Failure {
    why: Unplayable,
    news: u64,
}

struct Arrival {
    key: ThumbKey,
    picture: Result<TextureHandle, Unplayable>,
}

/// The pictures wanted and decoding, shared with the jobs.
#[derive(Default)]
struct Queue {
    /// In drawing order; a job takes the first.
    wanted: Vec<Request>,
    decoding: Vec<ThumbKey>,
}

/// Counts a job out when it ends, also when it panicked.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The memory tier and the workers' queue.
pub struct ThumbStore {
    memory: TextureMemory<ThumbKey>,
    shown: HashMap<ClipId, Shown>,
    failed: HashMap<ThumbKey, Failure>,
    /// How many news of the library there were.
    news: u64,
    queue: Arc<Mutex<Queue>>,
    jobs: Arc<AtomicUsize>,
    sender: Sender<Arrival>,
    arrivals: Receiver<Arrival>,
    tier: Arc<Mutex<DiskTier>>,
    maker: Maker,
    /// This frame's wishes, reused across frames.
    wanted: Vec<Request>,
    published_nothing: bool,
    fill: Fill,
}

impl ThumbStore {
    pub fn new(sources: &Sources) -> Self {
        let (sender, arrivals) = mpsc::channel();
        let tier = DiskTier::Closed { paths: sources.paths.clone(), clock: sources.clock.clone() };
        let (tier, maker) = (Arc::new(Mutex::new(tier)), Maker::of(sources));
        let fill = Fill::new(sources.library.clone(), tier.clone(), maker.clone());
        Self {
            memory: TextureMemory::new(&THUMBNAILS, MEMORY_BUDGET),
            shown: HashMap::new(),
            failed: HashMap::new(),
            news: 0,
            queue: Arc::default(),
            jobs: Arc::default(),
            sender,
            arrivals,
            tier,
            maker,
            wanted: Vec::new(),
            published_nothing: true,
            fill,
        }
    }

    /// Takes in the pictures that arrived; call once at the start of a frame.
    pub fn receive(&mut self, pass: u64, now: f64) {
        while let Ok(arrival) = self.arrivals.try_recv() {
            match arrival.picture {
                Ok(texture) => {
                    let key = arrival.key;
                    // A stand-in never takes the place of a sharp picture that came first.
                    if key.is_tiny() && self.shown.contains_key(&key.id) {
                        continue;
                    }
                    if let Some(old) = self.shown.remove(&key.id)
                        && old.key != key
                    {
                        self.memory.remove(&old.key);
                    }
                    self.memory.add(key.clone(), texture.resolution(), pass, now);
                    self.shown.insert(key.id, Shown { key, texture });
                }
                Err(why) => {
                    self.failed.insert(arrival.key, Failure { why, news: self.news });
                }
            }
        }
        self.wanted.clear();
    }

    /// Lets every texture go; what is drawn next is read anew.
    pub fn forget(&mut self) {
        for (_, shown) in self.shown.drain() {
            self.memory.remove(&shown.key);
        }
    }

    /// Whether the picture `key` failed, with no news since.
    fn has_failed(&self, key: &ThumbKey) -> bool {
        self.failed.get(key).is_some_and(|own| own.news == self.news)
    }

    /// The picture of `entry`, whose video is on this PC when `here` (`Model::is_here`), for a
    /// card `pixels_wide` physical pixels wide, drawn this frame; asks for it when the store
    /// lacks it at that width and place.
    pub fn thumb(
        &mut self,
        entry: &ClipEntry,
        here: bool,
        pixels_wide: f32,
        pass: u64,
        now: f64,
    ) -> Thumb {
        let key = ThumbKey::of(entry, here, pixels_wide);
        let has_key = self.shown.get(&entry.id).is_some_and(|shown| shown.key.covers(&key));
        if !has_key && !self.has_failed(&key) {
            let wants_stand_in = !self.shown.contains_key(&entry.id);
            self.wanted.push(Request { wants_stand_in, ..Request::of(key.clone(), entry) });
        }
        if let Some(shown) = self.shown.get(&entry.id) {
            self.memory.drawn(&shown.key, pass, now);
            let [width, height] = shown.texture.resolution();
            return Thumb::Ready {
                texture: shown.texture.id(),
                size: vec2(points(width), points(height)),
                is_blurred: shown.key.is_tiny(),
            };
        }
        self.failed.get(&key).map_or(Thumb::Loading, |own| Thumb::Failed(own.why))
    }

    /// Asks for the picture of a card about to scroll in, after every card drawn.
    pub fn prefetch(&mut self, entry: &ClipEntry, here: bool, pixels_wide: f32) {
        let key = ThumbKey::of(entry, here, pixels_wide);
        let has_key = self.shown.get(&entry.id).is_some_and(|shown| shown.key.covers(&key));
        if !has_key && !self.has_failed(&key) {
            self.wanted.push(Request::of(key, entry));
        }
    }

    /// Hands this frame's wishes to the workers and lets go of the textures nobody drew; call once
    /// at the end of a frame.
    pub fn dispatch(&mut self, spawner: &Spawner, ctx: &Context, pass: u64, now: f64) {
        let nothing = self.wanted.is_empty();
        if !(nothing && self.published_nothing) {
            let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
            let decoding = std::mem::take(&mut queue.decoding);
            queue.wanted.clear();
            queue
                .wanted
                .extend(self.wanted.drain(..).filter(|request| !decoding.contains(&request.key)));
            queue.decoding = decoding;
            let free = JOBS.saturating_sub(self.jobs.load(Ordering::SeqCst));
            let starts = free.min(queue.wanted.len());
            drop(queue);
            for _ in 0..starts {
                self.start_job(spawner, ctx);
            }
        }
        self.published_nothing = nothing;
        for key in self.memory.sweep(pass, now) {
            if self.shown.get(&key.id).is_some_and(|shown| shown.key == key) {
                self.shown.remove(&key.id);
            }
        }
    }

    fn start_job(&self, spawner: &Spawner, ctx: &Context) {
        self.jobs.fetch_add(1, Ordering::SeqCst);
        let slot = Slot(self.jobs.clone());
        let (queue, tier, maker) = (self.queue.clone(), self.tier.clone(), self.maker.clone());
        let (sender, ctx) = (self.sender.clone(), ctx.clone());
        spawner.spawn(move || {
            let _counted_out_when_dropped = slot;
            let request = {
                let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
                if queue.wanted.is_empty() {
                    return;
                }
                let request = queue.wanted.remove(0);
                queue.decoding.push(request.key.clone());
                request
            };
            let texture = |key: &ThumbKey, image: ColorImage| {
                ctx.load_texture(key.texture_name(), image, TextureOptions::LINEAR)
            };
            // The store is gone only when the page closed; nobody waits for a picture then.
            let picture = job::load(&request, &tier, &maker, |blurred| {
                let key = request.key.stand_in();
                let picture = Ok(texture(&key, blurred));
                let _page_closed = sender.send(Arrival { key, picture });
                ctx.request_repaint();
            });
            let picture = picture.map(|image| texture(&request.key, image));
            let _page_closed = sender.send(Arrival { key: request.key.clone(), picture });
            let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
            queue.decoding.retain(|key| *key != request.key);
        });
    }

    /// The library changed: clips off screen may have no picture (`fill`), and one that failed may come
    /// now (module doc).
    pub fn look_for_missing(&mut self) {
        self.fill.look();
        self.failed.retain(|_, own| own.news == self.news);
        self.news += 1;
    }

    /// Makes the missing pictures of clips off screen while `may_run` and no card waits for its
    /// own; call after [`Self::dispatch`].
    pub fn fill(&self, may_run: bool, spawner: &Spawner) {
        self.fill.set(may_run && !self.is_busy(), spawner);
    }

    /// The pixels of the picture shown for `id`; `None` while its card has none.
    pub fn picture_size(&self, id: ClipId) -> Option<[usize; 2]> {
        self.shown.get(&id).map(|shown| shown.texture.resolution())
    }

    /// Whether a card waits for its picture.
    pub fn is_busy(&self) -> bool {
        self.jobs.load(Ordering::SeqCst) > 0 || !self.published_nothing
    }
}

/// A texture side as a float; textures stay far below 65,536 pixels.
fn points(pixels: usize) -> f32 {
    f32::from(u16::try_from(pixels).unwrap_or(u16::MAX))
}

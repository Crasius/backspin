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
//! A card without a picture asks for its blurred stand-in and its sharp picture in one frame,
//! and two jobs take them at once. Only the sharp one may make a missing picture: the stand-in
//! is read from a stored picture or not at all, so a clip is decoded once, not once per job
//! (before, both jobs decoded it). A stand-in that found none is not asked for again until the
//! sharp picture is in.
//!
//! # Backfill
//!
//! Clips saved before the recorder wrote pictures, or whose picture went stale, get one once
//! ([`ThumbStore::backfill`]): after a frame that wanted no picture and with no picture job
//! running, one job makes the picture of the next clip of the library, newest first, that this
//! run has not checked yet, and writes it beside the clip. Its end wakes the UI, whose next frame
//! starts the next, so the backfill runs only while the Clips page draws: it pauses while the
//! editor is open (and plays), while the window is minimized, and whenever a visible card waits;
//! a visible card's job never waits behind more than one backfill job. Each clip is checked once
//! per run and place, and a clip whose picture is there costs a file read, never a decode: a
//! clip brought back from a copy is checked again, now that its video is here to decode.

mod job;
pub mod key;
#[cfg(test)]
#[path = "measure_tests.rs"]
mod measure_tests;
pub mod stand_in;
#[cfg(test)]
#[path = "store_tests.rs"]
mod store_tests;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use bsp_store::library::picture::Stamp;
use egui::{Context, TextureHandle, TextureId, TextureOptions, Vec2, vec2};
use ui_base::runtime::{Holder, Spawner, TextureMemory};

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

struct Arrival {
    key: ThumbKey,
    /// `None`: a stand-in without a stored picture to blur (module doc).
    picture: Result<Option<TextureHandle>, Unplayable>,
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

/// Marks the backfill job ended, also when it panicked.
struct Backfilling(Arc<AtomicBool>);

impl Drop for Backfilling {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// The memory tier and the workers' queue.
pub struct ThumbStore {
    memory: TextureMemory<ThumbKey>,
    shown: HashMap<ClipId, Shown>,
    failed: HashMap<ThumbKey, Unplayable>,
    /// The stand-ins that found no stored picture, until their sharp picture is in.
    bare: HashSet<ThumbKey>,
    queue: Arc<Mutex<Queue>>,
    jobs: Arc<AtomicUsize>,
    sender: Sender<Arrival>,
    arrivals: Receiver<Arrival>,
    tier: Arc<Mutex<DiskTier>>,
    maker: Maker,
    /// This frame's wishes, reused across frames.
    wanted: Vec<Request>,
    published_nothing: bool,
    /// The clips the backfill checked this run, with the stamp and the place (whether the video
    /// is here) they were checked at.
    checked: HashSet<(ClipId, Stamp, bool)>,
    backfilling: Arc<AtomicBool>,
    /// The library held a clip not checked yet in the last frame the page drew.
    backfill_left: bool,
}

impl ThumbStore {
    pub fn new(sources: &Sources) -> Self {
        let (sender, arrivals) = mpsc::channel();
        let tier = DiskTier::Closed { paths: sources.paths.clone(), clock: sources.clock.clone() };
        Self {
            memory: TextureMemory::new(&THUMBNAILS, MEMORY_BUDGET),
            shown: HashMap::new(),
            failed: HashMap::new(),
            bare: HashSet::new(),
            queue: Arc::default(),
            jobs: Arc::default(),
            sender,
            arrivals,
            tier: Arc::new(Mutex::new(tier)),
            maker: Maker::of(sources),
            wanted: Vec::new(),
            published_nothing: true,
            checked: HashSet::new(),
            backfilling: Arc::default(),
            backfill_left: false,
        }
    }

    /// Takes in the pictures that arrived; call once at the start of a frame.
    pub fn receive(&mut self, pass: u64, now: f64) {
        while let Ok(arrival) = self.arrivals.try_recv() {
            match arrival.picture {
                // A sharp picture that came first is what a stand-in waits for.
                Ok(None) if self.shown.contains_key(&arrival.key.id) => {}
                Ok(None) => {
                    self.bare.insert(arrival.key);
                }
                Ok(Some(texture)) => {
                    let key = arrival.key;
                    // A stand-in never takes the place of a sharp picture that came first.
                    if key.is_tiny() && self.shown.contains_key(&key.id) {
                        continue;
                    }
                    self.bare.remove(&key.stand_in());
                    if let Some(old) = self.shown.remove(&key.id)
                        && old.key != key
                    {
                        self.memory.remove(&old.key);
                    }
                    self.memory.add(key.clone(), texture.size(), pass, now);
                    self.shown.insert(key.id, Shown { key, texture });
                }
                Err(reason) => {
                    self.failed.insert(arrival.key, reason);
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
        if !self.shown.contains_key(&entry.id) {
            // The blurred stand-in first, from the stored picture or the cache only; it never
            // decodes, the sharp key's job makes a missing picture.
            let tiny = key.stand_in();
            if !self.failed.contains_key(&tiny) && !self.bare.contains(&tiny) {
                self.wanted.push(Request::of(tiny, entry));
            }
        }
        if !has_key && !self.failed.contains_key(&key) {
            self.wanted.push(Request::of(key.clone(), entry));
        }
        if let Some(shown) = self.shown.get(&entry.id) {
            self.memory.drawn(&shown.key, pass, now);
            let [width, height] = shown.texture.size();
            return Thumb::Ready {
                texture: shown.texture.id(),
                size: vec2(points(width), points(height)),
                is_blurred: shown.key.is_tiny(),
            };
        }
        self.failed.get(&key).map_or(Thumb::Loading, |reason| Thumb::Failed(*reason))
    }

    /// Asks for the picture of a card about to scroll in, after every card drawn.
    pub fn prefetch(&mut self, entry: &ClipEntry, here: bool, pixels_wide: f32) {
        let key = ThumbKey::of(entry, here, pixels_wide);
        let has_key = self.shown.get(&entry.id).is_some_and(|shown| shown.key.covers(&key));
        if !has_key && !self.failed.contains_key(&key) {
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
            let backfill = usize::from(self.backfilling.load(Ordering::SeqCst));
            let free = JOBS.saturating_sub(self.jobs.load(Ordering::SeqCst) + backfill);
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
            let picture = job::load(&request, &tier, &maker).map(|image| {
                image.map(|image| {
                    ctx.load_texture(request.key.texture_name(), image, TextureOptions::LINEAR)
                })
            });
            // The store is gone only when the page closed; nobody waits for the picture then.
            let _page_closed = sender.send(Arrival { key: request.key.clone(), picture });
            let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
            queue.decoding.retain(|key| *key != request.key);
        });
    }

    /// Starts the picture of the next clip of `library` that may lack one, after
    /// [`Self::dispatch`] (module doc, Backfill); `is_here` says whether a clip's video is on
    /// this PC (`Model::is_here`).
    pub fn backfill(
        &mut self,
        spawner: &Spawner,
        library: &[ClipEntry],
        is_here: impl Fn(ClipId) -> bool,
    ) {
        let checked = &self.checked;
        let next = library
            .iter()
            .map(|e| (e, (e.id, Stamp::of(e), is_here(e.id))))
            .find(|(_, check)| !checked.contains(check));
        // Also in a frame that starts none: a clip not checked yet is work left, whatever holds
        // its job back.
        self.backfill_left = next.is_some();
        let waits = !self.published_nothing || self.jobs.load(Ordering::SeqCst) > 0;
        if waits || self.backfilling.load(Ordering::SeqCst) {
            return;
        }
        let Some((entry, check)) = next else { return };
        self.checked.insert(check);
        self.backfilling.store(true, Ordering::SeqCst);
        let ended = Backfilling(self.backfilling.clone());
        let request = Request::of(ThumbKey::of(entry, check.2, 0.0), entry);
        let (tier, maker) = (self.tier.clone(), self.maker.clone());
        spawner.spawn(move || {
            let _ended_when_dropped = ended;
            job::backfill(&request, &tier, &maker);
        });
    }

    /// The pixels of the picture shown for `id`; `None` while its card has none.
    pub fn picture_size(&self, id: ClipId) -> Option<[usize; 2]> {
        self.shown.get(&id).map(|shown| shown.texture.size())
    }

    /// Whether pictures are still wanted, decoding or left to backfill.
    pub fn is_busy(&self) -> bool {
        self.jobs.load(Ordering::SeqCst) > 0
            || !self.published_nothing
            || self.backfilling.load(Ordering::SeqCst)
            || self.backfill_left
    }
}

/// A texture side as a float; textures stay far below 65,536 pixels.
fn points(pixels: usize) -> f32 {
    f32::from(u16::try_from(pixels).unwrap_or(u16::MAX))
}

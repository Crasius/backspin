//! The first frames of the clips around the open one (US-02): Previous and Next show the new
//! clip's first frame on the frame they are pressed, while the player still opens its file and
//! decodes the same frame again.
//!
//! | Cache | Holds | Revisit | Miss costs | Budget (our own) | Goes when |
//! |---|---|---|---|---|---|
//! | first frames ([`FirstFrames`], holder `first frames`) | one texture per clip, at most [`WIDTH`] pixels wide: the open clip's and its neighbours' | every Previous or Next | the player's open and first decode (tens of milliseconds) shown as a skeleton | [`HOT_BUDGET`] 16 MiB | the neighbours change ([`FirstFrames::keep_only`]), unseen for `UNSEEN_TEXTURE_SECONDS`, the stage closes |
//!
//! - **Key (US-09).** The clip's id, its file size and modified time: a rename keeps the frame, a
//!   rewritten file makes a new one.
//! - **Jobs.** One per clip on the app's background workers (below normal priority), after the
//!   open clip's own facts and strip jobs; `ui_player::stills::thumbnail` decodes the first keyframe only.
//!   No disk tier: one intra frame decodes in a few milliseconds, which a cold read would barely
//!   beat.
//! - **Memory (UM-04).** The decoded pixels move into the texture; nothing else keeps them.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::Sender;

use bsp_media::RgbaImage;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use ui_base::runtime::{Holder, Spawner, TextureMemory};

use crate::stage::jobs::Done;

static HOLDER: Holder = Holder::new("first frames");

/// Memory for first frames: three at [`WIDTH`] by 720 take about 11 MiB.
pub const HOT_BUDGET: usize = 16 * 1024 * 1024;
/// The widest a first frame is decoded: it stands for one or two frames until the player's own
/// frame replaces it, so the picture's full size would buy nothing (our own number).
pub const WIDTH: u32 = 1280;

/// What a first frame is made from (module doc, Key).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FirstKey {
    pub id: ClipId,
    pub bytes: u64,
    pub modified: i64,
}

impl FirstKey {
    pub fn of(entry: &ClipEntry) -> Self {
        Self {
            id: entry.id,
            bytes: entry.size.as_bytes(),
            modified: entry.modified.as_unix_millis(),
        }
    }
}

/// A first frame on the GPU and its pixel size.
pub struct FirstFrame {
    pub texture: TextureHandle,
    pub size: [u32; 2],
}

/// The first frames the stage holds and loads (module doc).
pub struct FirstFrames {
    memory: TextureMemory<FirstKey>,
    held: HashMap<FirstKey, FirstFrame>,
    loading: HashSet<FirstKey>,
    failed: HashSet<FirstKey>,
}

impl Default for FirstFrames {
    fn default() -> Self {
        Self {
            memory: TextureMemory::new(&HOLDER, HOT_BUDGET),
            held: HashMap::new(),
            loading: HashSet::new(),
            failed: HashSet::new(),
        }
    }
}

impl FirstFrames {
    /// Starts the job for the clip at `entry`, unless its frame is held, loading or failed.
    pub fn want(&mut self, entry: &ClipEntry, (spawner, done): (&Spawner, &Sender<Done>)) {
        let key = FirstKey::of(entry);
        if self.held.contains_key(&key) || self.loading.contains(&key) || self.failed.contains(&key)
        {
            return;
        }
        self.loading.insert(key);
        let (done, path) = (done.clone(), entry.video_path.clone());
        spawner.spawn(move || {
            let result = decode(&path);
            // The editor is gone when nobody listens; the frame is not needed then.
            let _editor_gone = done.send(Done::First { key, result });
        });
    }

    /// Takes a finished job's frame and uploads it.
    pub fn arrived(
        &mut self,
        ctx: &Context,
        key: FirstKey,
        result: Result<RgbaImage, String>,
        (pass, now): (u64, f64),
    ) {
        if !self.loading.remove(&key) {
            return;
        }
        let image = match result {
            Ok(image) => image,
            Err(reason) => {
                tracing::info!(%reason, "editor: no first frame ahead");
                self.failed.insert(key);
                return;
            }
        };
        let (Ok(width), Ok(height)) = (usize::try_from(image.width), usize::try_from(image.height))
        else {
            self.failed.insert(key);
            return;
        };
        let color = ColorImage::from_rgba_unmultiplied([width, height], &image.pixels);
        let texture = ctx.load_texture(format!("first {}", key.id), color, TextureOptions::LINEAR);
        self.memory.add(key, [width, height], pass, now);
        self.held.insert(key, FirstFrame { texture, size: [image.width, image.height] });
    }

    /// The first frame of `key` once it is on the GPU, marked as drawn.
    pub fn drawn(&mut self, key: &FirstKey, (pass, now): (u64, f64)) -> Option<&FirstFrame> {
        self.memory.drawn(key, pass, now);
        self.held.get(key)
    }

    pub fn has(&self, key: &FirstKey) -> bool {
        self.held.contains_key(key)
    }

    /// Lets go of every frame but those of `keys` (the open clip and its neighbours), and of
    /// those nobody drew for a while.
    pub fn keep_only(&mut self, keys: &[FirstKey], (pass, now): (u64, f64)) {
        let gone: Vec<FirstKey> =
            self.held.keys().filter(|key| !keys.contains(key)).copied().collect();
        for key in gone {
            self.memory.remove(&key);
            self.held.remove(&key);
        }
        // A neighbour's frame is drawn only once it is opened: the sweep spares the ones kept.
        for key in keys {
            if self.held.contains_key(key) {
                self.memory.drawn(key, pass, now);
            }
        }
        for key in self.memory.sweep(pass, now) {
            self.held.remove(&key);
        }
    }

    /// Lets go of everything (the stage closed, UM-02); a job still running finds its frame
    /// unwanted.
    pub fn clear(&mut self) {
        for key in self.held.keys() {
            self.memory.remove(key);
        }
        self.held.clear();
        self.loading.clear();
        self.failed.clear();
    }

    /// Frames held, for the memory walkthroughs.
    /// The clips a first frame was asked for: held, loading or failed.
    pub fn asked(&self) -> usize {
        self.held.len() + self.loading.len() + self.failed.len()
    }

    pub fn held(&self) -> usize {
        self.held.len()
    }
}

/// The clip's first keyframe, at most [`WIDTH`] wide.
fn decode(path: &Path) -> Result<RgbaImage, String> {
    ui_player::stills::thumbnail(path, TimeSpan::ZERO, TimeSpan::ZERO, WIDTH)
        .map_err(|error| error.to_string())
}

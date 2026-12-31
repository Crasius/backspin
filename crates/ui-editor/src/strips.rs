//! The pages' filmstrips: [`tokens::FILMSTRIP_FRAMES`] keyframes of each clip from
//! `ui_player::stills::filmstrip`, one texture per cell, through two tiers (US-07: hot in memory,
//! cold on disk). The cells are decoded at the preview popup's height ([`tokens::PREVIEW`] in
//! pixels, [`pixel_height`]), so the popup over the strip shows the cell under the pointer at its
//! own size and needs no decode of its own; the 86 px strip crops and scales them down (the strip
//! and the popup come from the strip worker).
//!
//! | Tier | Holds | Revisit | Miss costs | Budget | Goes when |
//! |---|---|---|---|---|---|
//! | hot ([`TextureMemory`] under "timeline strips") | the cell textures of the open clip and its neighbours | every frame a page shows | a cold read, or a keyframe decode per cell | [`HOT_BUDGET`] | the clip and its neighbours move on ([`Strips::keep_only`]); unseen for `UNSEEN_TEXTURE_SECONDS`; the stage closes |
//! | cold (the app's `ColdTier`) | the strip's RGBA cells, raw | on reopening a clip, after a restart | the decode | the tier's shared budget | the tier's least recently used rule |
//!
//! - **Key (US-09).** The clip's id, its file size and modified time, the cell count and the
//!   pixel height: a rename keeps the strip, a rewritten file or another zoom of the app makes a
//!   new one, a change to another clip touches nothing.
//! - **A clip only on a copy** has no file to decode. Its strip is the kept one
//!   (`bsp_store::library::strip`): the add-on that took the video off this PC wrote it before,
//!   so the job reads one small JPEG and nothing from the network. A clip that left before
//!   strips were kept gets its strip from the copy's keyframes ([`StripMaker`], only for the
//!   open clip, never for a neighbour), and that strip is kept, so the copy is read for it
//!   once. Kept strips are [`strip::KEPT_HEIGHT`] pixels high; the job shrinks one to the height asked
//!   for where that is less.
//! - **Many strips on one page** ([`height_of_all`]) share the budget: their cells are made as high as all
//!   of them fit.
//! - **Jobs.** One job per strip on the app's background workers (below normal priority): the open
//!   clip first, then its neighbours (US-02), so the visible strip never waits behind one off
//!   screen. A job reads the cold tier, else decodes and writes it there. The strip never gates the
//!   first frame: the cells show the field's ground until they arrive. Whose strip is not kept any more
//!   ([`Strips::keep_only`]) hands nothing over at its end, so a page that changes before its jobs are done
//!   holds the pixels of one page. A strip that is asked for again before that is the running job's: who goes
//!   back and forth between clips has none of them read twice.
//! - **Memory (UM-04).** The decoded pixels move into the textures; nothing else keeps them.
//! - **The ambient fill.** Each cell is also shrunk to the full-screen player's ambient picture
//!   (`crate::logic::ambient`) as it arrives, so that fill never decodes and changes only when
//!   the cell under the playhead does. The pictures are part of their strip: 16 of 32 by 18 pixels
//!   are 37 KB a strip, counted in the hot tier's budget, and they go when the strip goes. They
//!   are made with every strip, also outside full screen: the cells' pixels are gone after the
//!   upload (UM-04), so a picture made later would need a decode or a cold read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_media::RgbaImage;
use bsp_model::ids::ClipId;
use bsp_store::library::{ClipEntry, strip};
use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use ui_base::runtime::{ColdTier, Holder, Spawner, TextureMemory};
use ui_theme::theme::tokens;

use crate::logic::ambient;

static HOLDER: Holder = Holder::new("timeline strips");

/// Memory for strip textures: the open clip and its two neighbours at up to 1.5 pixels per point
/// (16 cells of 384 by 216 are 5.3 MB a strip; our own number).
pub const HOT_BUDGET: usize = 24 * 1024 * 1024;
/// The cold tier's key prefix and the payload layout's version.
const COLD_PREFIX: &str = "strip/v1";

/// Makes the cells of a clip that is only on a copy from the copy: so many cells, so many
/// pixels high. It reads the network, so it runs on a strip job (module doc).
pub type StripMaker = Arc<dyn Fn(usize, u32) -> Result<Vec<RgbaImage>, String> + Send + Sync>;

/// What a strip job made, or why there is none; [`Strips::arrived`] takes it.
pub struct Made {
    key: StripKey,
    strip: Result<StripImage, String>,
}

/// The one job for a strip, as its thread and the page see it.
#[derive(Clone)]
struct Job(Arc<Mutex<Wish>>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wish {
    Wanted,
    /// Nobody wants its strip now.
    Dropped,
    /// So it was when the job ended: whoever wants the strip has another one make it.
    Over,
}

impl Job {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Wish::Wanted)))
    }

    fn wish(&self) -> MutexGuard<'_, Wish> {
        // Whoever panicked left one of the three.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_wanted(&self) -> bool {
        *self.wish() == Wish::Wanted
    }

    /// Nobody wants its strip any more; whether the job still runs.
    fn is_dropped(&self) -> bool {
        let mut wish = self.wish();
        if *wish == Wish::Wanted {
            *wish = Wish::Dropped;
        }
        *wish == Wish::Dropped
    }

    /// Its strip is wanted again; whether that is still in time.
    fn is_taken_up(&self) -> bool {
        let mut wish = self.wish();
        if *wish == Wish::Dropped {
            *wish = Wish::Wanted;
        }
        *wish == Wish::Wanted
    }

    /// The job has the strip; whether anybody wants it.
    fn hands_over(&self) -> bool {
        let mut wish = self.wish();
        if *wish == Wish::Dropped {
            *wish = Wish::Over;
        }
        *wish == Wish::Wanted
    }
}

/// Where a strip job reads and writes besides the clip's video.
#[derive(Clone, Default)]
pub struct Stores {
    /// The app's disk tier; `None` keeps strips in memory only.
    pub cold: Option<Arc<ColdTier>>,
    /// The folder of the kept strips (module doc, A clip only on a copy).
    pub kept: Option<PathBuf>,
}

/// What a strip is made from (module doc, Key).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StripKey {
    pub id: ClipId,
    pub bytes: u64,
    pub modified: i64,
    pub cells: u16,
    pub height: u16,
}

impl StripKey {
    /// The strip of `entry` with cells `height` pixels high.
    pub fn of(entry: &ClipEntry, height: u16) -> Self {
        Self {
            id: entry.id,
            bytes: entry.size.as_bytes(),
            modified: entry.modified.as_unix_millis(),
            cells: u16::try_from(tokens::FILMSTRIP_FRAMES).unwrap_or(u16::MAX),
            height,
        }
    }

    /// The strip's entry in the cold tier.
    pub fn cold_key(&self) -> String {
        let Self { id, bytes, modified, cells, height } = self;
        format!("{COLD_PREFIX}/{id}/{bytes}/{modified}/{cells}x{height}")
    }
}

/// A strip's cells side by side in one picture.
#[derive(Debug)]
pub struct StripImage {
    pub cell_width: usize,
    pub height: usize,
    pub cells: usize,
    /// RGBA rows, `cell_width * cells` pixels wide.
    pub pixels: Vec<u8>,
}

impl StripImage {
    /// The cells of the film strip joined; `None` when they differ in size.
    pub fn join(cells: &[RgbaImage]) -> Option<Self> {
        let first = cells.first()?;
        let pixels: Vec<&[u8]> = cells.iter().map(|cell| cell.pixels.as_slice()).collect();
        Self::of_kept(strip::Strip::join(first.width, first.height, &pixels)?)
    }

    /// A kept strip's picture as a strip's.
    fn of_kept(kept: strip::Strip) -> Option<Self> {
        let strip::Strip { cell_width, height, cells, pixels } = kept;
        let size = |value: u32| usize::try_from(value).ok();
        Some(Self {
            cell_width: size(cell_width)?,
            height: size(height)?,
            cells: size(cells)?,
            pixels,
        })
    }

    /// The strip with cells `height` pixels high, or as it is when it is no higher.
    fn at_most(self, height: u16) -> Self {
        let height = usize::from(height);
        if self.height <= height || height == 0 {
            return self;
        }
        let cell_width = (self.cell_width * height).div_ceil(self.height);
        let whole = (self.cell_width * self.cells, self.height);
        let means = bsp_media::box_means(&self.pixels, whole, (cell_width * self.cells, height));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "means of bytes"
        )]
        let byte = |mean: f32| mean.round() as u8;
        let pixels = means
            .into_iter()
            .flat_map(|[red, green, blue]| [byte(red), byte(green), byte(blue), u8::MAX]);
        Self { cell_width, height, cells: self.cells, pixels: pixels.collect() }
    }

    /// The strip as the picture that is kept.
    fn into_kept(self) -> Option<strip::Strip> {
        let size = |value: usize| u32::try_from(value).ok();
        let (cell_width, height, cells) =
            (size(self.cell_width)?, size(self.height)?, size(self.cells)?);
        Some(strip::Strip { cell_width, height, cells, pixels: self.pixels })
    }

    /// The cold tier's payload: the three sizes, then the pixels.
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(12 + self.pixels.len());
        for value in [self.cell_width, self.height, self.cells] {
            bytes.extend_from_slice(&u32::try_from(value).unwrap_or(u32::MAX).to_le_bytes());
        }
        bytes.extend_from_slice(&self.pixels);
        bytes
    }

    /// A cold entry read back; `None` for a payload that does not add up.
    fn decode(bytes: &[u8]) -> Option<Self> {
        let word = |at: usize| -> Option<usize> {
            let raw: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
            usize::try_from(u32::from_le_bytes(raw)).ok()
        };
        let (cell_width, height, cells) = (word(0)?, word(4)?, word(8)?);
        let pixels = bytes.get(12..)?.to_vec();
        let expected = cell_width.checked_mul(height)?.checked_mul(cells)?.checked_mul(4)?;
        (expected == pixels.len() && expected > 0).then_some(Self {
            cell_width,
            height,
            cells,
            pixels,
        })
    }
}

/// A strip on the GPU: one texture per cell.
pub struct Strip {
    /// Held so the cells stay on the GPU while the strip is.
    textures: Vec<TextureHandle>,
    /// The cells' ids, for the filmstrip painter and the popup.
    pub cells: Vec<Option<TextureId>>,
    /// One cell's width over its height.
    pub aspect: f32,
    /// Each cell shrunk for the full-screen player's ambient fill (`crate::logic::ambient`).
    ambient: Vec<TextureHandle>,
}

impl Strip {
    /// The cell of the strip at `fraction` of the clip.
    pub fn cell_at(&self, fraction: f32) -> Option<TextureId> {
        self.cells.get(cell_index(fraction, self.cells.len())).copied().flatten()
    }

    /// The ambient fill's picture of the cell at `fraction` of the clip: it changes only when
    /// that cell does.
    pub fn ambient_at(&self, fraction: f32) -> Option<TextureId> {
        self.ambient.get(cell_index(fraction, self.ambient.len())).map(TextureHandle::id)
    }
}

/// The cell of `count` at `fraction` of the clip.
fn cell_index(fraction: f32, count: usize) -> usize {
    #[expect(clippy::cast_precision_loss, reason = "a strip has 16 cells")]
    let at = (fraction.clamp(0.0, 1.0) * count as f32).floor();
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped above")]
    let index = (at as usize).min(count.saturating_sub(1));
    index
}

/// The cells' pixel height at `pixels_per_point`: the popup's height in pixels (module doc).
pub fn pixel_height(pixels_per_point: f32) -> u16 {
    let pixels = (tokens::PREVIEW.y * pixels_per_point).round().clamp(1.0, f32::from(u16::MAX));
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped above")]
    let height = pixels as u16;
    height
}

/// How high the cells of the strips of films of these sizes are where all of them stand on one page:
/// [`pixel_height`], or half of that as often as it takes until they fit into [`HOT_BUDGET`] together.
pub fn height_of_all(films: &[[u32; 2]], pixels_per_point: f32) -> u16 {
    let mut height = pixel_height(pixels_per_point);
    while height > 1 && bytes_of_all(films, height) > HOT_BUDGET {
        height /= 2;
    }
    height
}

/// What the strips of films of these sizes hold with cells `height` pixels high.
fn bytes_of_all(films: &[[u32; 2]], height: u16) -> usize {
    let height = usize::from(height);
    let pixels = |[across, down]: &[u32; 2]| {
        let [across, down] = [*across, *down].map(|side| usize::try_from(side).unwrap_or(0).max(1));
        (height * across).div_ceil(down) * height + ambient::SIZE[0] * ambient::SIZE[1]
    };
    4 * tokens::FILMSTRIP_FRAMES * films.iter().map(pixels).sum::<usize>()
}

/// The strips the editor holds and loads (module doc).
pub struct Strips {
    memory: TextureMemory<StripKey>,
    held: HashMap<StripKey, Strip>,
    /// Those a job works on, wanted or not, and those it could not make; both with whether the video was on
    /// this PC then.
    loading: HashMap<StripKey, (Job, bool)>,
    failed: HashMap<StripKey, bool>,
}

impl Default for Strips {
    fn default() -> Self {
        Self {
            memory: TextureMemory::new(&HOLDER, HOT_BUDGET),
            held: HashMap::new(),
            loading: HashMap::new(),
            failed: HashMap::new(),
        }
    }
}

impl Strips {
    /// Starts the job for `key` of the clip whose video is, or was, at `video`, unless it is
    /// held, loading or failed; `deliver` gets what it made, on the job's thread, while that is still
    /// wanted. `here` says whether the video is on this PC: of a clip only on a copy the path is never
    /// opened.
    pub fn want(
        &mut self,
        key: StripKey,
        video: &Path,
        (spawner, deliver): (&Spawner, impl FnOnce(Made) + Send + 'static),
        (stores, here, maker): (&Stores, bool, Option<StripMaker>),
    ) {
        if self.knows(&key, here) {
            return;
        }
        let job = self.begins(key, here);
        let (stores, path) = (stores.clone(), video.to_path_buf());
        spawner.spawn(move || {
            let strip = load(key, here.then_some(path.as_path()), &stores, maker.as_ref());
            // On the disk it is found the next time.
            if job.hands_over() {
                deliver(Made { key, strip });
            }
        });
    }

    fn begins(&mut self, key: StripKey, here: bool) -> Job {
        let job = Job::new();
        self.loading.insert(key, (job.clone(), here));
        job
    }

    /// Whether nothing is to be made for `key`: its strip is held or loading, or it failed and its video is
    /// where it was then. A job that still runs is for whoever asks now, also when nobody wanted its strip
    /// meanwhile.
    fn knows(&self, key: &StripKey, here: bool) -> bool {
        self.held.contains_key(key)
            || self.loading.get(key).is_some_and(|(job, _)| job.is_taken_up())
            || self.failed.get(key) == Some(&here)
    }

    /// Takes a finished job's strip and uploads it, unless nobody wants it any more.
    pub fn arrived(&mut self, ctx: &Context, made: Made, (pass, now): (u64, f64)) {
        let Made { key, strip } = made;
        let Some((_, was_here)) = self.loading.remove(&key).filter(|(job, _)| job.is_wanted())
        else {
            return;
        };
        let image = match strip {
            Ok(image) => image,
            Err(reason) => {
                tracing::info!(%reason, "editor: no timeline strip");
                self.failed.insert(key, was_here);
                return;
            }
        };
        // The cells and their ambient pictures, in pixels.
        let [small_width, small_height] = ambient::SIZE;
        let pixels = image.cells * (image.cell_width * image.height + small_width * small_height);
        let size = [pixels, 1];
        let row = image.cell_width * 4;
        let mut ambient = Vec::with_capacity(image.cells);
        let textures: Vec<TextureHandle> = (0..image.cells)
            .map(|cell| {
                let mut pixels = Vec::with_capacity(row * image.height);
                for line in image.pixels.chunks_exact(row * image.cells) {
                    pixels.extend_from_slice(&line[cell * row..(cell + 1) * row]);
                }
                let small = ambient::shrink(&pixels, image.cell_width, image.height);
                let small = ColorImage::from_rgba_unmultiplied(ambient::SIZE, &small);
                let name = format!("strip {} ambient {cell}", key.id);
                ambient.push(ctx.load_texture(name, small, TextureOptions::LINEAR));
                let color =
                    ColorImage::from_rgba_unmultiplied([image.cell_width, image.height], &pixels);
                let name = format!("strip {} cell {cell}", key.id);
                ctx.load_texture(name, color, TextureOptions::LINEAR)
            })
            .collect();
        let cells = textures.iter().map(|texture| Some(texture.id())).collect();
        #[expect(clippy::cast_precision_loss, reason = "cell sizes are far below 2^24")]
        let aspect = image.cell_width as f32 / image.height as f32;
        self.memory.add(key, size, pass, now);
        self.held.insert(key, Strip { textures, cells, aspect, ambient });
    }

    /// The strip of `key` once it is on the GPU, marked as drawn.
    pub fn drawn(&mut self, key: &StripKey, (pass, now): (u64, f64)) -> Option<&Strip> {
        self.memory.drawn(key, pass, now);
        self.held.get(key)
    }

    pub fn is_loading(&self, key: &StripKey) -> bool {
        self.loading.get(key).is_some_and(|(job, _)| job.is_wanted())
    }

    /// Lets go of every strip but those of `keys` (the open clip and its neighbours, US-02),
    /// and of those nobody drew for a while.
    pub fn keep_only(&mut self, keys: &[StripKey], (pass, now): (u64, f64)) {
        let gone: Vec<StripKey> =
            self.held.keys().filter(|key| !keys.contains(key)).copied().collect();
        for key in gone {
            self.memory.remove(&key);
            self.held.remove(&key);
        }
        self.loading.retain(|key, (job, _)| keys.contains(key) || job.is_dropped());
        self.failed.retain(|key, _| keys.contains(key));
        for key in self.memory.sweep(pass, now) {
            self.held.remove(&key);
        }
    }

    /// Lets go of everything (the editor closed, UM-02); a job still running finds its strip
    /// unwanted.
    pub fn clear(&mut self) {
        for key in self.held.keys() {
            self.memory.remove(key);
        }
        self.held.clear();
        self.loading.retain(|_, (job, _)| job.is_dropped());
        self.failed.clear();
    }

    /// Strips held, for the memory walkthroughs.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// Cell textures held, for the memory walkthroughs.
    pub fn held_cells(&self) -> usize {
        self.held.values().map(|strip| strip.textures.len()).sum()
    }
}

/// The strip from the cold tier, else decoded (and written there); of a clip whose video is not
/// on this PC, [`away`].
fn load(
    key: StripKey,
    video: Option<&Path>,
    stores: &Stores,
    maker: Option<&StripMaker>,
) -> Result<StripImage, String> {
    let cold_key = key.cold_key();
    let cold = stores.cold.as_deref();
    if let Some(image) =
        cold.and_then(|tier| tier.read(&cold_key)).and_then(|bytes| StripImage::decode(&bytes))
    {
        return Ok(image);
    }
    let Some(path) = video else {
        return away(key, stores.kept.as_deref(), maker).map(|kept| kept.at_most(key.height));
    };
    let cells = ui_player::stills::filmstrip(path, usize::from(key.cells), u32::from(key.height))
        .map_err(|error| error.to_string())?;
    let image =
        StripImage::join(&cells).ok_or_else(|| "the strip's cells differ in size".to_owned())?;
    if let Some(tier) = cold {
        tier.write(cold_key, image.encode());
    }
    Ok(image)
}

/// The strip of a clip whose video is not on this PC: the kept one, else made from the copy and
/// kept (module doc, A clip only on a copy).
fn away(
    key: StripKey,
    kept: Option<&Path>,
    maker: Option<&StripMaker>,
) -> Result<StripImage, String> {
    let read = kept.and_then(|dir| strip::read(dir, key.id, key.bytes, u32::from(key.cells)));
    if let Some(image) = read.and_then(StripImage::of_kept) {
        return Ok(image);
    }
    let maker = maker.ok_or("the clip's video is not on this PC and no strip was kept")?;
    let cells = maker(usize::from(key.cells), strip::KEPT_HEIGHT)?;
    let unequal = || "the strip's cells differ in size".to_owned();
    let made = StripImage::join(&cells).and_then(StripImage::into_kept).ok_or_else(unequal)?;
    if let Some(dir) = kept
        && let Err(error) = strip::write(dir, key.id, key.bytes, &made)
    {
        tracing::info!(%error, "editor: the strip made from the copy is not kept");
    }
    StripImage::of_kept(made).ok_or_else(unequal)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bsp_model::ids::ClipId;

    use super::*;

    fn cell(value: u8) -> RgbaImage {
        RgbaImage { width: 2, height: 2, pixels: vec![value; 16] }
    }

    #[test]
    fn cells_join_row_by_row_and_survive_the_cold_tier() {
        let image = StripImage::join(&[cell(1), cell(2)]).expect("joins");
        assert_eq!((image.cell_width, image.height, image.cells), (2, 2, 2));
        // Row 0: two pixels of cell 1, then two of cell 2.
        assert_eq!(&image.pixels[..16], [[1; 8], [2; 8]].concat().as_slice());
        let back = StripImage::decode(&image.encode()).expect("decodes");
        assert_eq!((back.cell_width, back.cells, &back.pixels), (2, 2, &image.pixels));
        assert!(StripImage::decode(&image.encode()[..20]).is_none(), "a cut payload is a miss");
        let odd = RgbaImage { width: 3, height: 2, pixels: vec![0; 24] };
        assert!(StripImage::join(&[cell(1), odd]).is_none());
    }

    /// Regression: every strip on a page was made at the popup's height, so eight of them held 40 MiB.
    #[test]
    fn many_strips_on_one_page_fit_the_budget_together() {
        let film = [1920, 1080];
        assert_eq!(height_of_all(&[film; 3], 1.5), 216, "three are the viewer's own");
        for count in [4, 5, 8, 40] {
            let films = vec![film; count];
            let height = height_of_all(&films, 1.5);
            assert!(bytes_of_all(&films, height) <= HOT_BUDGET, "{count} strips {height} high");
            assert!(height == 216 || bytes_of_all(&films, 2 * height) > HOT_BUDGET, "{count}");
        }
        assert_eq!(height_of_all(&[], 1.5), 216);
        // A kept strip is higher than its place on such a page: its job shrinks it, cell by cell.
        let tall = |value: u8| RgbaImage { width: 16, height: 8, pixels: vec![value; 512] };
        let kept = StripImage::join(&[tall(30), tall(200)]).expect("joins").at_most(4);
        assert_eq!((kept.cell_width, kept.height, kept.cells), (8, 4, 2));
        assert_eq!(kept.pixels.len(), 4 * 16 * 4);
        assert_eq!(
            (kept.pixels[7 * 4], kept.pixels[8 * 4]),
            (30, 200),
            "no cell runs into the next"
        );
        assert_eq!(kept.at_most(99).height, 4, "a lower one stays as it is");
    }

    /// Regression: a strip that could not be made while the clip was only on a copy was not made when its
    /// video came back.
    #[test]
    fn a_strip_that_failed_is_asked_for_again_when_its_clip_comes_back() {
        let ctx = Context::default();
        let key =
            StripKey { id: ClipId::from_u128(4), bytes: 9, modified: 0, cells: 2, height: 99 };
        let mut strips = Strips::default();
        assert!(strips.begins(key, false).hands_over());
        let strip = Err("nothing to make it from".to_owned());
        strips.arrived(&ctx, Made { key, strip }, (0, 0.0));
        assert!(strips.knows(&key, false));
        assert!(!strips.knows(&key, true), "its video is here now");
        strips.keep_only(&[key], (1, 0.0));
        assert!(strips.knows(&key, false));
        strips.keep_only(&[], (2, 0.0));
        assert!(!strips.knows(&key, false), "nobody shows it any more");
    }

    /// Regression: a page that changed before its strips were there held those of both pages, 40 MiB and more.
    #[test]
    fn a_strip_nobody_shows_any_more_is_not_taken_over() {
        let ctx = Context::default();
        let key = StripKey { id: ClipId::from_u128(5), bytes: 9, modified: 0, cells: 2, height: 2 };
        let mut strips = Strips::default();
        let image = || Ok(StripImage::join(&[cell(1), cell(2)]).expect("joins"));
        let made = || Made { key, strip: image() };
        let first = strips.begins(key, true);
        strips.keep_only(&[], (1, 0.0));
        assert!(!first.hands_over(), "nobody wants it");
        assert!(!strips.knows(&key, true), "its job is over: another one makes it");

        // One that is dropped on its way to the page.
        assert!(strips.begins(key, true).hands_over());
        strips.keep_only(&[], (2, 0.0));
        strips.arrived(&ctx, made(), (3, 0.0));
        assert_eq!((strips.held(), strips.loading.len()), (0, 0));

        assert!(strips.begins(key, true).hands_over());
        strips.arrived(&ctx, made(), (4, 0.0));
        assert_eq!((strips.held(), strips.is_loading(&key)), (1, false));
    }

    /// Regression: whoever went back and forth between clips whose strips were not there yet had a job read the
    /// same clip again each time, beside the one that still did.
    #[test]
    fn a_strip_that_is_wanted_again_comes_from_the_job_that_still_runs() {
        let ctx = Context::default();
        let key = StripKey { id: ClipId::from_u128(6), bytes: 9, modified: 0, cells: 2, height: 2 };
        let mut strips = Strips::default();
        let job = strips.begins(key, true);
        for pass in 1..4 {
            strips.keep_only(&[], (pass, 0.0));
            assert!(!strips.is_loading(&key), "nobody waits for it");
            assert!(strips.knows(&key, true), "no other job begins");
            assert!(strips.is_loading(&key));
        }
        // The same when the page closes and opens again.
        strips.clear();
        assert!(strips.knows(&key, true));
        assert!(job.hands_over());
        let strip = Ok(StripImage::join(&[cell(1), cell(2)]).expect("joins"));
        strips.arrived(&ctx, Made { key, strip }, (4, 0.0));
        assert_eq!(strips.held(), 1);
    }

    #[test]
    fn a_clip_only_on_a_copy_gets_its_kept_strip_and_reads_the_copy_for_it_once() {
        let dir = std::env::temp_dir().join(format!("bsp-kept-strip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the test's own folder");
        let key =
            StripKey { id: ClipId::from_u128(41), bytes: 9000, modified: 0, cells: 2, height: 99 };
        let stores = Stores { cold: None, kept: Some(dir.clone()) };
        let none = load(key, None, &stores, None);
        assert!(none.is_err(), "no kept strip and nothing to make one from");
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let maker: StripMaker = Arc::new(move |cells, height| {
            count.fetch_add(1, Ordering::Relaxed);
            assert_eq!((cells, height), (2, strip::KEPT_HEIGHT), "made as it is kept");
            let grey = |value: u8| RgbaImage { width: 16, height: 8, pixels: vec![value; 512] };
            Ok(vec![grey(30), grey(200)])
        });
        let made = load(key, None, &stores, Some(&maker)).expect("made from the copy");
        assert_eq!((made.cell_width, made.height, made.cells), (16, 8, 2));
        // The second open reads the kept strip: no maker is needed, and none is asked.
        let kept = load(key, None, &stores, None).expect("the kept strip");
        assert_eq!((kept.cell_width, kept.height, kept.cells), (16, 8, 2));
        assert!(kept.pixels[0] < 70 && kept.pixels[16 * 4] > 160, "dark, then light");
        let again = load(key, None, &stores, Some(&maker)).expect("the kept strip");
        assert_eq!(again.cells, 2);
        assert_eq!(asked.load(Ordering::Relaxed), 1, "the copy was read once");
        std::fs::remove_dir_all(&dir).expect("the test's own folder goes");
    }
}

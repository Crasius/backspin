//! The region pass for the HUD detectors (DT-04): a profile's regions reduced to per-cell class
//! bits ([`ClassMasks`]) on the GPU, read back a few KB at a time without waiting (PL-06).
//!
//! - **Semantics:** exactly `bsp_model::detect::reduce` (its module doc, rules 1 to 6), bit for
//!   bit. The pixel boxes come from `RegionSpec::pixel_box` itself; the shader sums each cell's
//!   bytes as integers, rebuilds the CPU's `f32` mean with its rounding (D3D11's divide is not
//!   exact), and evaluates the constraints in the CPU's order without fused multiply-adds.
//! - **HDR**: an FP16 capture's texels are tone-mapped to SDR bytes before they are summed
//!   (module `tone`, in the engine's state, [`RegionStats::set_tone`]), so a profile's rules hold
//!   on an HDR game as on an SDR one. The bytes come from the shader's float math, so on an FP16
//!   source "bit for bit" holds against the CPU's reduction of the same bytes, not against a CPU
//!   tone map.
//! - **Contrast:** a class with a `Contrast` (rule 6) is all integers. The thread of a cell sums
//!   the cells of the block above it and of the block below it from the source texture and
//!   compares the cross products. That is the simplest shape that is exact: no second pass and
//!   no buffer of cell sums between two dispatches, at the price of reading the blocks' pixels
//!   once per cell (THE FINALS: 24 cells of 2 x 2 pixels for each of the banner's 27,648 cells
//!   at 1440p). It needs a thread per cell: the products fit 32 bits for cells of at most 64
//!   pixels. A region whose cells get a group each is refused when one of its cells could have
//!   both blocks; a grid with too few rows for that (THE FINALS' two dead-state regions) passes
//!   at any size, and the class holds nowhere in it, as on the CPU.
//! - **Shape:** a thread group of 64 threads serves one region in one of two ways ([`Mapping`]),
//!   chosen per region whenever the frame size changes:
//!   - *A thread per cell* when the region's largest cell holds at most 64 pixels, one per thread
//!     of a group: the group is a tile of 32 x 2 cells, one mask word per class and tile row. Each
//!     thread sums its cell alone and runs its tail (three exact divisions and the classes) next
//!     to 63 others. THE FINALS banner (384 x 72 cells of 1.5 to 3 pixels a side from 1080p to
//!     2160p) takes 432 groups this way, where one group per cell took 27,648 and left at least
//!     55 of a group's 64 threads idle on a cell of at most 3 x 3 pixels. Its two dead-state
//!     regions (160 x 30 and 24 x 25 cells) add 88 groups.
//!   - *A group per cell* for larger cells: the 64 threads share the cell's pixels, each reads at
//!     least one, and thread 0 runs the tail.
//!
//!   The trade-off: a thread per cell does the least work per cell but reads its pixels one after
//!   the other, so its latency grows with the cell; a group per cell reads 64 at a time but pays
//!   two barriers and a tail that runs alone, once per cell, and below 64 pixels it leaves threads
//!   without a pixel. The boundary at 64 is our own choice, not measured against others.
//! - **Limits:** [`RegionLayout::new`] checks the shape: at most [`MAX_REGIONS`] regions (the
//!   shader's constant arrays; our own "a few"), `MAX_CLASSES` classes of `MAX_CONSTRAINTS`
//!   constraints and a contrast within its bounds (`bsp_model::detect`), and masks of at most
//!   128 MiB, the buffer size every D3D11
//!   device offers ([`MAX_WORDS`]). The plan per frame size checks at most 2^24 pixels per cell
//!   (the sums stay exact in 32 bits and the means in `f32`). The groups are numbered across the
//!   regions; a pass of more than 65,535 groups, D3D11's limit per dispatch dimension, folds into
//!   rows of 65,535. The mask limit holds a layout to 2^30 cells, so the rows stay within the
//!   limit as well.
//! - **Flow:** [`RegionStats::submit`] clears the output buffer, dispatches the groups, copies the
//!   buffer into the next of [`READBACK_SLOTS`] staging buffers and flushes, at the detector rate
//!   (at most 10 Hz). [`RegionStats::poll`] maps the oldest pending copy with `DO_NOT_WAIT` and
//!   scatters it into the caller's masks, or returns `None` while the GPU is behind. With three
//!   slots a result is read about two submissions later; a fourth submission before any read
//!   overwrites the oldest result and counts it ([`RegionStats::dropped`]).
//! - **Cost:** the pass is timed like the conversion ([`RegionStats::take_mean_gpu_us`]; DT-04
//!   budget 100 us). Submit and poll allocate nothing; [`RegionStats::masks`] allocates the masks
//!   once at setup.

use bsp_model::detect::{ClassMasks, ColourClass, MAX_CLASSES, MAX_CONSTRAINTS, RegionSpec};
use bsp_model::time::Timestamp;
use bsp_model::units::{CaptureFormat, FrameSize};

use crate::error::GpuError;
use crate::pending::PendingRing;
use crate::platform::compute::{
    ComputeShader, ConstantBuffer, FloatRules, MAX_GROUPS_PER_DIMENSION, Pass, dispatch,
};
use crate::platform::masks::{MAX_WORDS, MaskBuffers};
use crate::platform::{CaptureTexture, GpuDevice};
use crate::timer::GpuTimer;
use crate::tone::{self, ToneState};

const SHADER: &str = include_str!("shaders/regions.hlsl");

/// Regions per pass at most (`MAX_REGIONS` in `regions.hlsl`).
pub const MAX_REGIONS: usize = 8;

/// Staging buffers between the GPU and the CPU (module doc, Flow).
pub const READBACK_SLOTS: usize = 3;

/// A group's threads (`numthreads(TILE_W, TILE_H, 1)` in `regions.hlsl`), which are also the
/// cells of a tile when a thread serves one cell: one mask word wide, two rows high.
const TILE_W: u32 = 32;
const TILE_H: u32 = 2;
const GROUP_THREADS: u32 = TILE_W * TILE_H;

/// Pixels per cell at most: 255 * 2^24 still fits the shader's 32-bit sums.
const MAX_CELL_PIXELS: u64 = 1 << 24;

const MAX_RULES: usize = MAX_CLASSES * MAX_CONSTRAINTS;

/// The error of a pass beyond D3D11's dispatch; the mask limit keeps layouts below it.
const GROUPS_LIMIT: &str = "more than 65535 x 65535 thread groups, D3D11's dispatch limit";

// Word offsets of the `Regions` constant buffer in `regions.hlsl`.
const BOXES: usize = 0;
const GRIDS: usize = BOXES + 4 * MAX_REGIONS;
const SPANS: usize = GRIDS + 4 * MAX_REGIONS;
const RULE_WEIGHTS: usize = SPANS + 4 * MAX_REGIONS;
const RULE_REST: usize = RULE_WEIGHTS + 4 * MAX_RULES;
const COUNTS: usize = RULE_REST + 4 * MAX_RULES;
const CLASS_RULES: usize = COUNTS + 4;
const CLASS_BLOCKS: usize = CLASS_RULES + 4 * MAX_CLASSES;
const TONE: usize = CLASS_BLOCKS + 4 * MAX_CLASSES;
const WORDS: usize = TONE + tone::WORDS;

/// How the shader maps a region's cells to threads at one frame size (module doc, Shape).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mapping {
    /// A tile of `TILE_W x TILE_H` cells per group, one thread per cell.
    ThreadPerCell,
    /// One cell per group, its pixels shared by the group's threads.
    GroupPerCell,
}

impl Mapping {
    /// The mapping for a region whose largest cell holds `pixels` pixels.
    fn for_cells_of(pixels: u64) -> Result<Self, GpuError> {
        if pixels > MAX_CELL_PIXELS {
            return Err(GpuError::InvalidRegions(
                "a cell spans more than 2^24 pixels, the most the shader sums exactly",
            ));
        }
        Ok(if pixels <= u64::from(GROUP_THREADS) {
            Self::ThreadPerCell
        } else {
            Self::GroupPerCell
        })
    }
}

/// One region's grid and where its mask words start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grid {
    width: u16,
    height: u16,
    first_word: usize,
    words: usize,
}

impl Grid {
    /// The pixels of the largest cell in a box of `width x height` (rule 2: at least one a side).
    fn largest_cell(&self, width: u32, height: u32) -> u64 {
        let side = |len: u32, cells: u16| u64::from(len.div_ceil(u32::from(cells.max(1))).max(1));
        side(width, self.width) * side(height, self.height)
    }

    /// The thread groups the region takes under `mapping`.
    fn groups(&self, mapping: Mapping) -> u32 {
        let (width, height) = (u32::from(self.width), u32::from(self.height));
        match mapping {
            Mapping::ThreadPerCell => width.div_ceil(TILE_W) * height.div_ceil(TILE_H),
            Mapping::GroupPerCell => width * height,
        }
    }
}

/// The constant buffer and the dispatch for frames of one size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FramePlan {
    words: [u32; WORDS],
    /// Thread groups along x and y; zero when no region covers a pixel.
    groups: [u32; 2],
}

/// The regions and classes laid out for the shader (pure; the GPU part is [`RegionStats`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RegionLayout {
    specs: Vec<RegionSpec>,
    grids: Vec<Grid>,
    classes: u8,
    /// The fewest rows a grid needs for a cell to have both blocks of a contrast class; `None`
    /// without such a class (module doc, Contrast).
    contrast_rows: Option<u32>,
    /// The constant words that do not depend on the frame size (grids, rules).
    base: [u32; WORDS],
    words: usize,
}

impl RegionLayout {
    pub(crate) fn new(regions: &[RegionSpec], classes: &[ColourClass]) -> Result<Self, GpuError> {
        if regions.is_empty() || regions.len() > MAX_REGIONS {
            return Err(GpuError::InvalidRegions("1 to 8 regions, the shader's constant arrays"));
        }
        if classes.is_empty() || classes.len() > MAX_CLASSES {
            return Err(GpuError::InvalidRegions("1 to 8 colour classes"));
        }
        let class_count = u8::try_from(classes.len()).unwrap_or(u8::MAX);
        let mut base = [0_u32; WORDS];
        let mut words = 0_usize;
        let mut grids = Vec::with_capacity(regions.len());
        for (index, spec) in regions.iter().enumerate() {
            // Rule 5 of bsp_model::detect, as `ClassMasks::new` lays it out.
            let words_per_row = usize::from(spec.grid_w).div_ceil(32);
            let grid = Grid {
                width: spec.grid_w,
                height: spec.grid_h,
                first_word: words,
                words: usize::from(class_count) * usize::from(spec.grid_h) * words_per_row,
            };
            words = words.checked_add(grid.words).filter(|&n| n <= MAX_WORDS).ok_or(
                GpuError::InvalidRegions(
                    "masks over 128 MiB, the buffer size of every D3D11 device",
                ),
            )?;
            let to_word = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
            put(
                &mut base,
                GRIDS + 4 * index,
                [
                    u32::from(grid.width),
                    u32::from(grid.height),
                    to_word(grid.first_word),
                    to_word(words_per_row),
                ],
            );
            grids.push(grid);
        }
        for (c, class) in classes.iter().enumerate() {
            if class.constraints.len() > MAX_CONSTRAINTS {
                return Err(GpuError::InvalidRegions("at most 4 constraints per class"));
            }
            let rules = u32::try_from(class.constraints.len()).unwrap_or(0);
            put(&mut base, CLASS_RULES + 4 * c, [rules, 0, 0, 0]);
            if let Some(contrast) = class.contrast {
                if !contrast.in_bounds() {
                    return Err(GpuError::InvalidRegions(
                        "a contrast block of over 8 rows or 9 columns",
                    ));
                }
                let block = [contrast.skip, contrast.rows, contrast.reach, contrast.threshold];
                put(&mut base, CLASS_BLOCKS + 4 * c, block.map(u32::from));
            }
            for (k, rule) in class.constraints.iter().enumerate() {
                let [w0, w1, w2, w3, w4] = rule.weights.map(|w| i32::from(w).cast_unsigned());
                let threshold = i32::from(rule.threshold).cast_unsigned();
                let at = 4 * (c * MAX_CONSTRAINTS + k);
                put(&mut base, RULE_WEIGHTS + at, [w0, w1, w2, w3]);
                put(&mut base, RULE_REST + at, [w4, threshold, 0, 0]);
            }
        }
        let contrast_rows = classes
            .iter()
            .filter_map(|class| class.contrast)
            .map(|c| 2 * (u32::from(c.skip) + u32::from(c.rows)) + 1)
            .min();
        let specs = regions.to_vec();
        Ok(Self { specs, grids, classes: class_count, contrast_rows, base, words })
    }

    /// The constants and the dispatch for frames of `frame` pixels (module doc, Shape and
    /// Limits): the base plus each region's pixel box, mapping and first group. The tone map's
    /// levels are the source's, [`RegionStats::submit`] adds them.
    pub(crate) fn plan(&self, frame: FrameSize) -> Result<FramePlan, GpuError> {
        let mut words = self.base;
        let mut groups = 0_u32;
        for (index, (spec, grid)) in self.specs.iter().zip(&self.grids).enumerate() {
            let (x0, y0, x1, y1) = spec.pixel_box(frame.width, frame.height);
            let (width, height) = (x1 - x0, y1 - y0);
            let mapping = Mapping::for_cells_of(grid.largest_cell(width, height))?;
            // Rule 1: an empty box leaves every cell clear, so it takes no group.
            let taken = if width == 0 || height == 0 { 0 } else { grid.groups(mapping) };
            let blocks = self.contrast_rows.is_some_and(|rows| u32::from(grid.height) >= rows);
            if blocks && taken > 0 && mapping == Mapping::GroupPerCell {
                return Err(GpuError::InvalidRegions(
                    "a contrast class on cells of more than 64 pixels, which get no thread each",
                ));
            }
            let per_thread = u32::from(mapping == Mapping::ThreadPerCell);
            put(&mut words, BOXES + 4 * index, [x0, y0, width, height]);
            put(&mut words, SPANS + 4 * index, [groups, per_thread, 0, 0]);
            groups = groups.checked_add(taken).ok_or(GpuError::InvalidRegions(GROUPS_LIMIT))?;
        }
        let row = groups.min(MAX_GROUPS_PER_DIMENSION);
        let rows = groups.div_ceil(row.max(1));
        if rows > MAX_GROUPS_PER_DIMENSION {
            return Err(GpuError::InvalidRegions(GROUPS_LIMIT));
        }
        let regions = u32::try_from(self.specs.len()).unwrap_or(0);
        put(&mut words, COUNTS, [regions, u32::from(self.classes), row, groups]);
        Ok(FramePlan { words, groups: [row, rows] })
    }

    /// Whether `masks` has one mask per region with the region's grid and the classes.
    pub(crate) fn fits(&self, masks: &[ClassMasks]) -> bool {
        masks.len() == self.grids.len()
            && masks.iter().zip(&self.grids).all(|(mask, grid)| {
                mask.grid_w() == grid.width
                    && mask.grid_h() == grid.height
                    && mask.classes() == self.classes
                    && mask.words().len() == grid.words
            })
    }

    /// Copies each region's words of the read-back buffer into its mask; `out` must fit.
    pub(crate) fn scatter(&self, words: &[u32], out: &mut [ClassMasks]) {
        for (mask, grid) in out.iter_mut().zip(&self.grids) {
            if let Some(src) = words.get(grid.first_word..grid.first_word + grid.words) {
                mask.words_mut().copy_from_slice(src);
            }
        }
    }

    /// Fresh masks shaped for [`Self::scatter`].
    pub(crate) fn masks(&self) -> Vec<ClassMasks> {
        self.grids
            .iter()
            .map(|grid| ClassMasks::new(grid.width, grid.height, self.classes))
            .collect()
    }
}

fn put(words: &mut [u32; WORDS], at: usize, values: [u32; 4]) {
    if let Some(slot) = words.get_mut(at..at + 4) {
        slot.copy_from_slice(&values);
    }
}

/// The GPU region pass (module doc).
pub struct RegionStats {
    layout: RegionLayout,
    shader: ComputeShader,
    constants: ConstantBuffer<WORDS>,
    buffers: MaskBuffers,
    pending: PendingRing<Timestamp, READBACK_SLOTS>,
    /// The tone map's state for an HDR source ([`RegionStats::set_tone`]).
    tone: ToneState,
    /// The frame size, format and tone map's state the constant buffer holds, and its dispatch.
    planned: Option<(FrameSize, CaptureFormat, ToneState, [u32; 2])>,
    timer: GpuTimer,
}

impl RegionStats {
    pub fn new(
        device: &GpuDevice,
        regions: &[RegionSpec],
        classes: &[ColourClass],
    ) -> Result<Self, GpuError> {
        let layout = RegionLayout::new(regions, classes)?;
        Ok(Self {
            shader: ComputeShader::compile(
                device,
                "regions",
                &[tone::SOURCE, SHADER].concat(),
                FloatRules::Ieee,
            )?,
            constants: ConstantBuffer::new(device)?,
            buffers: MaskBuffers::new(device, layout.words, READBACK_SLOTS)?,
            pending: PendingRing::new(),
            tone: ToneState::SDR,
            planned: None,
            timer: GpuTimer::new(device)?,
            layout,
        })
    }

    /// Sets the tone map's state for the next passes over an HDR source (module `tone`, Peak and
    /// state); [`ToneState::SDR`] until the first call.
    pub fn set_tone(&mut self, state: ToneState) {
        self.tone = state;
    }

    /// Whether a pass over `regions` and `classes` opens and runs on frames of `frame` pixels:
    /// the checks of [`Self::new`] and of the first [`Self::submit`] at that size, without a
    /// device.
    pub fn check(
        regions: &[RegionSpec],
        classes: &[ColourClass],
        frame: FrameSize,
    ) -> Result<(), GpuError> {
        RegionLayout::new(regions, classes)?.plan(frame)?;
        Ok(())
    }

    /// One mask per region, shaped for [`Self::poll`]; allocate them once at setup.
    pub fn masks(&self) -> Vec<ClassMasks> {
        self.layout.masks()
    }

    /// Queues the pass over `source`, tagged with the frame's time.
    pub fn submit(
        &mut self,
        device: &GpuDevice,
        source: &CaptureTexture,
        tag: Timestamp,
    ) -> Result<(), GpuError> {
        let (frame, format, state) = (source.size(), source.format(), self.tone);
        let groups = match self.planned {
            Some((size, planned, tone, groups))
                if size == frame && planned == format && tone == state =>
            {
                groups
            }
            _ => {
                let plan = self.layout.plan(frame)?;
                let mut words = plan.words;
                put(&mut words, TONE, tone::constants(format, state));
                self.constants.update(device, &words);
                self.planned = Some((frame, format, state, plan.groups));
                plan.groups
            }
        };
        self.timer.poll(device)?;
        self.timer.begin(device);
        self.buffers.clear(device);
        if groups[0] > 0 {
            let pass = Pass {
                shader: &self.shader,
                constants: &self.constants,
                sampler: None,
                sources: source.srv_slot(),
                targets: self.buffers.uav_slot(),
            };
            dispatch(device, &pass, groups);
        }
        self.timer.end(device);
        let slot = self.pending.push(tag);
        self.buffers.copy_to_staging(device, slot);
        device.flush();
        Ok(())
    }

    /// Blocks until the oldest pending result can be read; the tests' only.
    #[cfg(test)]
    pub(crate) fn finish(&self, device: &GpuDevice) {
        let (slot, _) = self.pending.oldest().expect("a pending pass");
        self.buffers.finish(device, slot);
    }

    /// Writes the oldest finished result into `out` (from [`Self::masks`]) and returns its tag;
    /// `None` while the GPU has not finished it or nothing is pending. Never waits.
    pub fn poll(
        &mut self,
        device: &GpuDevice,
        out: &mut [ClassMasks],
    ) -> Result<Option<Timestamp>, GpuError> {
        if !self.layout.fits(out) {
            return Err(GpuError::MaskShape);
        }
        let Some((slot, tag)) = self.pending.oldest() else { return Ok(None) };
        let layout = &self.layout;
        let read = self.buffers.read(device, slot, |words| layout.scatter(words, out))?;
        if read.is_none() {
            return Ok(None);
        }
        self.pending.complete(slot);
        Ok(Some(tag))
    }

    /// Results overwritten before they were read (module doc, Flow).
    pub fn dropped(&self) -> u64 {
        self.pending.dropped()
    }

    /// The mean GPU time of the passes since the last call, in microseconds.
    pub fn take_mean_gpu_us(&mut self) -> Option<u32> {
        self.timer.take_mean_us()
    }
}

#[cfg(test)]
#[path = "regions_tests.rs"]
mod tests;

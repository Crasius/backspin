//! GPU load and GPU statistics, for the end-to-end check next to a game-like GPU load (rule
//! `pipeline`, PL-07 and Game-impact check).
//!
//! - **Load** ([`GpuLoad`]): a stand-in for a game's GPU work. Its own D3D11 device on the adapter
//!   of the primary monitor (the game's in the check, where the pattern window runs), at normal
//!   GPU priority: the process keeps its default GPU scheduling class and the device its default
//!   thread priority. Each iteration is [`CHUNKS`] compute dispatches, each submitted on its own
//!   as a game submits its frame in parts, of a shader that runs a calibrated number of
//!   dependent multiply-adds per thread over 2^20 threads. At start the loop count is
//!   calibrated so an iteration takes `busy / rate` seconds of GPU time alone. With `busy` below
//!   1 the iterations start at `rate` per second on absolute deadlines (a high-resolution
//!   waitable timer), like a game capped at that frame rate; with `busy` 1 they run back to back,
//!   like a GPU-bound game. At most [`IN_FLIGHT`] iterations are queued (a game's render-ahead);
//!   a further one waits for the oldest to finish.
//! - **What it counts** ([`PhaseReport`]): per phase the iterations finished and their rate per
//!   wall-clock second, and per iteration its frame time (the GPU timestamp at its end minus the
//!   one at the previous iteration's end, a game's frame-to-frame time) and its busy time (its
//!   own start to end stamps, which include any other context the GPU ran in between), each as
//!   p50 and p99. A recorder that costs the game shows as a lower rate, a longer p99 frame time
//!   or a longer busy time.
//! - **Phases** ([`GpuLoad::phase`]): the caller names the stretch that follows, such as "alone"
//!   before the recorder starts and "recording" while it records; each call ends the previous
//!   phase and returns its report.
//! - **Statistics** ([`ProcessGpu`]): this process's use of each node (engine) of an adapter as
//!   the kernel's graphics scheduler counts it, through `D3DKMTQueryStatistics`: running time,
//!   context switches and the command packets submitted, by type. Microsoft documents that thunk
//!   only as reserved for system use \[docs\]; Task Manager's per-process GPU columns show the
//!   same kind of numbers \[untested\]. Read only for the calling process. The packet counts are
//!   exact; the running time is not GPU execution time: the engine's process showed 6 to 13 ms
//!   of it per frame on the 3D node of an otherwise idle GPU and 0.2 ms next to a busy load, for
//!   passes its timer queries measure at under 0.1 ms (the engine's end-to-end
//!   check), so it counts at most as an upper bound.
//! - **Memory** ([`DedicatedMemory`]): this process's dedicated GPU memory, read two ways for the
//!   capture's session-restart check (`bsp-capture` test `session_restarts`): DXGI's usage of the
//!   adapter's local segment group, read in the process, and the per-process performance counter
//!   Task Manager shows, read through `Get-Counter` in a `pwsh` child ([`dedicated_counter`],
//!   which reads any process). The counter is the reading that showed the capture leak, so the
//!   checks decide on it; the DXGI reading is printed beside it and stays unproven for capture
//!   buffers until a leaking run shows it moving with the counter.
//!
//! - **Engine use** ([`utilization_3d`]): a process's 3D engine utilization as Task Manager shows
//!   it, through `Get-Counter` like the memory counter; for this process or for the compositor,
//!   which does WGC's copies, so a capture's cost shows there.
//!
//! All of it acts on the calling process only (rule `anticheat`, AC-01); the counters are the
//! system's own and are read, never set.

mod platform;

use std::collections::VecDeque;
use std::fmt::{self, Write as _};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::core::{Error, Result};

use platform::{Event, LoadDevice, RawNode, Stamps, Timer};

/// Dispatches per iteration, each submitted on its own (module doc, Load).
pub const CHUNKS: u32 = 4;
/// Iterations queued at most (module doc, Load).
pub const IN_FLIGHT: usize = 2;
/// How long an iteration may take before the load gives up: a hang guard, far above any setting.
const ITERATION_LIMIT: TimeSpan = TimeSpan::from_secs(2);
/// Calibration rounds at most, and the error at which it stops early.
const CALIBRATION_ROUNDS: u32 = 16;
const CALIBRATION_ERROR: f64 = 0.03;
/// Samples a phase keeps at most: 10 minutes at 240 iterations a second.
const PHASE_SAMPLES: usize = 144_000;

/// How heavy the load is: `rate` iterations a second, each `busy / rate` seconds of GPU time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuLoadConfig {
    pub rate: u32,
    /// The share of each period the GPU works, above 0 and at most 1; 1 runs back to back.
    pub busy: f64,
}

impl GpuLoadConfig {
    /// `<rate>:<busy>`, such as `144:0.9`; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let (rate, busy) = text.trim().split_once(':')?;
        let config = Self { rate: rate.trim().parse().ok()?, busy: busy.trim().parse().ok()? };
        let valid = config.rate > 0 && config.busy > 0.0 && config.busy <= 1.0;
        valid.then_some(config)
    }

    fn period(self) -> TimeSpan {
        TimeSpan::from_hns(10_000_000 / i64::from(self.rate))
    }

    fn paced(self) -> bool {
        self.busy < 1.0
    }

    /// The GPU time one dispatch should take, in nanoseconds.
    fn chunk_nanos(self) -> f64 {
        self.busy * 1e9 / f64::from(self.rate) / f64::from(CHUNKS)
    }
}

impl fmt::Display for GpuLoadConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mode = if self.paced() { "paced" } else { "back to back" };
        write!(f, "{} iterations/s at {:.0} % busy ({mode})", self.rate, self.busy * 100.0)
    }
}

/// p50 and p99 of a set of durations, in microseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Percentiles {
    pub p50: u64,
    pub p99: u64,
}

impl Percentiles {
    /// Nearest rank: the smallest value at or above `percent` % of the samples.
    fn of(nanos: &mut [u64]) -> Self {
        nanos.sort_unstable();
        let at = |percent: usize| {
            let rank = (nanos.len() * percent).div_ceil(100);
            nanos.get(rank.saturating_sub(1)).map_or(0, |n| n / 1000)
        };
        Self { p50: at(50), p99: at(99) }
    }
}

/// What the load did in one phase (module doc, What it counts).
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseReport {
    pub name: String,
    pub iterations: u64,
    pub seconds: f64,
    /// Frame time: GPU end to the previous iteration's GPU end.
    pub frame_us: Percentiles,
    /// Busy time: the iteration's own GPU start to end.
    pub busy_us: Percentiles,
    /// Iterations whose GPU clock changed during them, left out of the percentiles.
    pub disjoint: u64,
    /// This process's running time on the adapter's busiest node over the phase.
    pub running: TimeSpan,
}

impl PhaseReport {
    /// Iterations finished per wall-clock second.
    #[expect(clippy::cast_precision_loss, reason = "iteration counts stay far below 2^52")]
    pub fn rate(&self) -> f64 {
        if self.seconds > 0.0 { self.iterations as f64 / self.seconds } else { 0.0 }
    }
}

impl fmt::Display for PhaseReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let share = self.running.as_secs_f64() / self.seconds.max(f64::EPSILON) * 100.0;
        write!(f, "gpu load {}: ", self.name)?;
        write!(
            f,
            "{} iterations in {:.2} s = {:.2}/s, frame p50 {} us p99 {} us, busy p50 {} us p99 \
             {} us, {} disjoint, GPU running {:.1} % of the phase",
            self.iterations,
            self.seconds,
            self.rate(),
            self.frame_us.p50,
            self.frame_us.p99,
            self.busy_us.p50,
            self.busy_us.p99,
            self.disjoint,
            share,
        )
    }
}

/// The samples of the running phase.
struct Phase {
    name: String,
    started: Timestamp,
    usage: Option<ProcessGpu>,
    frames: Vec<u64>,
    busy: Vec<u64>,
    iterations: u64,
    disjoint: u64,
}

impl Phase {
    fn new(name: &str, luid: u64) -> Self {
        Self {
            name: name.to_owned(),
            started: QpcClock.now(),
            usage: ProcessGpu::read(luid).ok(),
            frames: Vec::with_capacity(PHASE_SAMPLES),
            busy: Vec::with_capacity(PHASE_SAMPLES),
            iterations: 0,
            disjoint: 0,
        }
    }

    fn report(mut self, luid: u64) -> PhaseReport {
        let seconds = QpcClock.now().since(self.started).as_secs_f64();
        let grown = match (ProcessGpu::read(luid), &self.usage) {
            (Ok(now), Some(before)) => now.since(before).busiest(),
            _ => None,
        };
        let running = grown.map_or(TimeSpan::ZERO, |node| node.running);
        PhaseReport {
            name: self.name,
            iterations: self.iterations,
            seconds,
            frame_us: Percentiles::of(&mut self.frames),
            busy_us: Percentiles::of(&mut self.busy),
            disjoint: self.disjoint,
            running,
        }
    }
}

/// The load's thread and its phases (module doc, Load); it stops and is joined on drop.
pub struct GpuLoad {
    config: GpuLoadConfig,
    stop: Arc<AtomicBool>,
    phase: Arc<Mutex<Phase>>,
    luid: u64,
    loops: u32,
    thread: Option<JoinHandle<Result<()>>>,
}

impl GpuLoad {
    /// Creates the device, calibrates the loop count and starts the load in a phase named
    /// "calibrated"; returns once it runs.
    pub fn start(config: GpuLoadConfig) -> Result<Self> {
        let (ready, started) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("gpu load".to_owned())
            .spawn(move || run(config, &thread_stop, &ready))
            .map_err(|e| Error::new(E_INVALIDARG, e.to_string()))?;
        let Ok((luid, loops, phase)) = started.recv() else {
            let error = thread.join().ok().and_then(Result::err);
            return Err(error.unwrap_or_else(|| Error::new(E_INVALIDARG, "the GPU load ended")));
        };
        Ok(Self { config, stop, phase, luid, loops, thread: Some(thread) })
    }

    pub fn config(&self) -> GpuLoadConfig {
        self.config
    }

    /// The loop count the calibration chose.
    pub fn loops(&self) -> u32 {
        self.loops
    }

    /// Ends the running phase, returns its report and starts the phase `name`.
    pub fn phase(&self, name: &str) -> PhaseReport {
        let next = Phase::new(name, self.luid);
        let ended = std::mem::replace(
            &mut *self.phase.lock().unwrap_or_else(PoisonError::into_inner),
            next,
        );
        ended.report(self.luid)
    }

    /// Stops the load and returns the last phase's report, or why the load failed.
    pub fn stop(mut self) -> Result<PhaseReport> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().map_err(|_| Error::new(E_INVALIDARG, "the GPU load panicked"))??;
        }
        Ok(self.phase("stopped"))
    }
}

impl Drop for GpuLoad {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // The test that drops a running load has failed already; its error adds nothing.
            let _ended = thread.join();
        }
    }
}

type Started = (u64, u32, Arc<Mutex<Phase>>);

/// The load thread: the device, the calibration, then iterations until `stop`.
fn run(config: GpuLoadConfig, stop: &AtomicBool, ready: &mpsc::Sender<Started>) -> Result<()> {
    let device = LoadDevice::new()?;
    let slots = [Slot::new(&device)?, Slot::new(&device)?];
    let loops = calibrate(&device, &slots[0], config)?;
    device.set_loops(loops);
    let phase = Arc::new(Mutex::new(Phase::new("calibrated", device.luid())));
    // The caller waits on the other end; it is gone only when it panicked.
    let _told = ready.send((device.luid(), loops, Arc::clone(&phase)));
    let timer = Timer::new()?;
    let (mut queued, mut next_slot) = (VecDeque::with_capacity(IN_FLIGHT), 0);
    let mut last_end = None;
    let mut due = QpcClock.now();
    while !stop.load(Ordering::Relaxed) {
        if queued.len() == IN_FLIGHT
            && let Some(oldest) = queued.pop_front()
        {
            finish(&device, &slots, oldest, &phase, &mut last_end)?;
        }
        if config.paced() {
            timer.sleep(due.since(QpcClock.now()))?;
            due = due + config.period();
            // A load that fell a period behind starts its next iteration at once, never a burst.
            let now = QpcClock.now();
            if now.since(due) > config.period() {
                due = now;
            }
        }
        let slot = slots.get(next_slot).ok_or_else(|| Error::from(E_INVALIDARG))?;
        slot.submit(&device)?;
        queued.push_back(next_slot);
        next_slot = (next_slot + 1) % IN_FLIGHT;
    }
    while let Some(oldest) = queued.pop_front() {
        finish(&device, &slots, oldest, &phase, &mut last_end)?;
    }
    Ok(())
}

/// One iteration's queries and its completion event.
struct Slot {
    stamps: Stamps,
    done: Event,
}

impl Slot {
    fn new(device: &LoadDevice) -> Result<Self> {
        Ok(Self { stamps: device.stamps()?, done: Event::new()? })
    }

    fn submit(&self, device: &LoadDevice) -> Result<()> {
        device.begin(&self.stamps);
        for _ in 0..CHUNKS {
            device.dispatch_and_flush();
        }
        device.end(&self.stamps);
        device.signal(&self.done)
    }

    /// Waits for the iteration and returns its GPU start and end, `None` when disjoint.
    fn wait(&self, device: &LoadDevice) -> Result<Option<(u64, u64)>> {
        self.done.wait(ITERATION_LIMIT)?;
        device.read(&self.stamps)
    }
}

/// Waits for the iteration in `slot` and adds it to the running phase.
fn finish(
    device: &LoadDevice,
    slots: &[Slot; IN_FLIGHT],
    slot: usize,
    phase: &Mutex<Phase>,
    last_end: &mut Option<u64>,
) -> Result<()> {
    let slot = slots.get(slot).ok_or_else(|| Error::from(E_INVALIDARG))?;
    let stamps = slot.wait(device)?;
    let mut phase = phase.lock().unwrap_or_else(PoisonError::into_inner);
    phase.iterations += 1;
    let Some((start, end)) = stamps else {
        phase.disjoint += 1;
        *last_end = None;
        return Ok(());
    };
    if phase.busy.len() < PHASE_SAMPLES {
        phase.busy.push(end.saturating_sub(start));
        if let Some(previous) = last_end.replace(end) {
            phase.frames.push(end.saturating_sub(previous));
        }
    }
    Ok(())
}

/// The loop count at which one dispatch takes the configured GPU time, from single iterations
/// alone on the GPU (module doc, Load).
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "GPU times far below 2^52 ns; the loop count is clamped into u32 before the cast"
)]
fn calibrate(device: &LoadDevice, slot: &Slot, config: GpuLoadConfig) -> Result<u32> {
    let target = config.chunk_nanos();
    let mut loops = 256_u32;
    for _ in 0..CALIBRATION_ROUNDS {
        device.set_loops(loops);
        slot.submit(device)?;
        let Some((start, end)) = slot.wait(device)? else { continue };
        let per_chunk = end.saturating_sub(start) as f64 / f64::from(CHUNKS);
        let ratio = (target / per_chunk.max(1.0)).clamp(0.125, 8.0);
        let next = (f64::from(loops) * ratio).round().clamp(1.0, f64::from(u32::MAX)) as u32;
        if (ratio - 1.0).abs() < CALIBRATION_ERROR {
            return Ok(next);
        }
        loops = next;
    }
    Ok(loops)
}

/// The kernel's queue packet types (`D3DKMT_QUEUEPACKET_TYPE`), in its order.
pub const QUEUE_PACKETS: [&str; 8] =
    ["render", "deferred", "system", "flip", "wait", "signal", "device", "software"];

/// One node's use by this process (module doc, Statistics).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NodeUsage {
    pub node: u32,
    pub running: TimeSpan,
    pub context_switches: u32,
    /// Queue packets submitted, by [`QUEUE_PACKETS`] type: `render` counts the command buffers
    /// the user-mode driver submitted, `wait` and `signal` the fence operations.
    pub queue: [u32; 8],
    /// DMA buffers the scheduler sent to the GPU (`D3DKMT_ClientRenderBuffer` packets).
    pub dma_packets: u32,
}

/// This process's use of every node of an adapter (module doc, Statistics).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessGpu {
    pub nodes: Vec<NodeUsage>,
}

impl ProcessGpu {
    /// The counters now, for the adapter `luid`; they only grow.
    pub fn read(luid: u64) -> Result<Self> {
        let raw = platform::own_nodes(luid)?;
        let nodes = (0_u32..).zip(raw).map(|(node, raw)| usage(node, &raw)).collect();
        Ok(Self { nodes })
    }

    /// What grew since `earlier`, node by node.
    #[must_use]
    pub fn since(&self, earlier: &Self) -> Self {
        let nodes = self
            .nodes
            .iter()
            .zip(&earlier.nodes)
            .map(|(now, then)| NodeUsage {
                node: now.node,
                running: TimeSpan::from_hns(now.running.as_hns() - then.running.as_hns()),
                context_switches: now.context_switches.wrapping_sub(then.context_switches),
                queue: std::array::from_fn(|i| now.queue[i].wrapping_sub(then.queue[i])),
                dma_packets: now.dma_packets.wrapping_sub(then.dma_packets),
            })
            .collect();
        Self { nodes }
    }

    /// The node with the longest running time.
    pub fn busiest(&self) -> Option<NodeUsage> {
        self.nodes.iter().copied().max_by_key(|n| n.running.as_hns())
    }

    /// The nodes with any use, one per line, each count per frame of the `frames` the span held.
    #[expect(
        clippy::cast_precision_loss,
        reason = "frame counts and running times far below 2^52, printed as rates"
    )]
    pub fn describe(&self, frames: u64) -> String {
        let per = |n: f64| if frames > 0 { n / frames as f64 } else { 0.0 };
        let mut text = String::new();
        let used = |n: &&NodeUsage| n.running.as_hns() > 0 || n.queue.iter().any(|&q| q > 0);
        for n in self.nodes.iter().filter(used) {
            let us = n.running.as_hns() as f64 / 10.0;
            // Writing into a String cannot fail.
            let _infallible = write!(text, "  node {}: running {:.1} us", n.node, per(us));
            for (name, count) in QUEUE_PACKETS.iter().zip(n.queue).filter(|(_, c)| *c > 0) {
                let _infallible = write!(text, ", {name} {:.2}", per(f64::from(count)));
            }
            let (dma, switches) = (f64::from(n.dma_packets), f64::from(n.context_switches));
            let _infallible =
                writeln!(text, ", DMA {:.2}, context switches {:.2}", per(dma), per(switches));
        }
        text
    }
}

fn usage(node: u32, raw: &RawNode) -> NodeUsage {
    NodeUsage {
        node,
        running: TimeSpan::from_hns(raw.running),
        context_switches: raw.context_switches,
        queue: raw.queue,
        dma_packets: raw.dma[0],
    }
}

/// This process's dedicated GPU memory in bytes, read two ways (module doc, Memory).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DedicatedMemory {
    /// DXGI's local segment usage of the device's adapter
    /// (`IDXGIAdapter3::QueryVideoMemoryInfo`, node 0). Unproven for capture buffers: the
    /// surfaces WGC shares from the compositor may be counted in another segment group or in
    /// another process, so this reading does not decide a check (module doc, Memory).
    pub dxgi: u64,
    /// [`dedicated_counter`] for this process, as Task Manager shows it: the reading a check
    /// decides on.
    pub counter: u64,
}

impl DedicatedMemory {
    /// Both readings now, for the adapter of `device`. The counter read starts a `pwsh` and takes
    /// about a second.
    pub fn read(device: &ID3D11Device) -> Result<Self> {
        let dxgi = platform::local_memory_usage(device)?;
        Ok(Self { dxgi, counter: dedicated_counter(std::process::id())? })
    }
}

/// The dedicated GPU memory of process `pid` in bytes, summed over every adapter, from the
/// `\GPU Process Memory(pid_<pid>_*)\Dedicated Usage` performance counters through `Get-Counter`
/// in a `pwsh` child. The error names the cause: the spawn's error, or pwsh's exit status with
/// its stderr and stdout.
pub fn dedicated_counter(pid: u32) -> Result<u64> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let counter = format!("\\GPU Process Memory(pid_{pid}_*)\\Dedicated Usage");
    let script = format!(
        "[uint64]((Get-Counter -Counter '{counter}' -ErrorAction Stop).CounterSamples | \
         Measure-Object CookedValue -Sum).Sum"
    );
    let mut command = Command::new("pwsh");
    command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    command.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null());
    #[expect(clippy::disallowed_methods, reason = "a test's own reading waits for its pwsh")]
    let output = command
        .output()
        .map_err(|e| Error::new(E_FAIL, format!("starting pwsh for Get-Counter: {e}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    match stdout.trim().parse() {
        Ok(bytes) if output.status.success() => Ok(bytes),
        _ => Err(Error::new(
            E_FAIL,
            format!(
                "Get-Counter '{counter}' exited {}: stderr {:?}, stdout {:?}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim(),
                stdout.trim(),
            ),
        )),
    }
}

/// Whose 3D engine use [`utilization_3d`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuProcess {
    Pid(u32),
    /// The Desktop Window Manager, which composes what WGC delivers.
    Compositor,
}

/// The mean 3D engine utilization in percent of `process` over `seconds` one-second samples,
/// summed over its engines of type 3D on every adapter, from the `\GPU Engine(pid_<pid>_*
/// engtype_3D)\Utilization Percentage` counters through `Get-Counter` in a `pwsh` child, as Task
/// Manager shows it (module doc, Memory). Samples Windows marks invalid (an engine instance that
/// came or went between two samples) are left out. Blocks for the samples. The error names the
/// cause as [`dedicated_counter`]'s does.
pub fn utilization_3d(process: GpuProcess, seconds: u32) -> Result<f64> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let pid = match process {
        GpuProcess::Pid(pid) => pid.to_string(),
        GpuProcess::Compositor => "(Get-Process dwm -ErrorAction Stop).Id".to_owned(),
    };
    let script = format!(
        "$id = {pid}; $samples = Get-Counter -Counter \"\\GPU Engine(pid_$($id)_*engtype_3D)\\\
         Utilization Percentage\" -SampleInterval 1 -MaxSamples {seconds} -ErrorAction \
         SilentlyContinue; $sums = $samples | ForEach-Object {{ ($_.CounterSamples | \
         Where-Object Status -eq 0 | Measure-Object CookedValue -Sum).Sum }}; \
         if (-not $sums) {{ exit 1 }}; $mean = ($sums | Measure-Object -Average).Average; \
         ([double]$mean).ToString([cultureinfo]::InvariantCulture)"
    );
    let mut command = Command::new("pwsh");
    command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    command.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null());
    #[expect(clippy::disallowed_methods, reason = "a test's own reading waits for its pwsh")]
    let output = command
        .output()
        .map_err(|e| Error::new(E_FAIL, format!("starting pwsh for Get-Counter: {e}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    match stdout.trim().parse() {
        Ok(percent) if output.status.success() => Ok(percent),
        _ => Err(Error::new(
            E_FAIL,
            format!(
                "Get-Counter of the 3D engines of {process:?} exited {}: stderr {:?}, stdout {:?}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim(),
                stdout.trim(),
            ),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configs_read_as_rate_and_busy_share() {
        let paced = GpuLoadConfig::parse("144:0.9").unwrap();
        assert_eq!(paced, GpuLoadConfig { rate: 144, busy: 0.9 });
        assert!(paced.paced());
        assert!(!GpuLoadConfig::parse(" 60 : 1 ").unwrap().paced());
        for bad in ["144", "0:0.5", "144:0", "144:1.5", "x:0.5"] {
            assert_eq!(GpuLoadConfig::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn percentiles_take_the_nearest_rank() {
        let mut nanos: Vec<u64> = (1..=100).map(|us| us * 1000).collect();
        assert_eq!(Percentiles::of(&mut nanos), Percentiles { p50: 50, p99: 99 });
        assert_eq!(Percentiles::of(&mut []), Percentiles::default());
    }
}

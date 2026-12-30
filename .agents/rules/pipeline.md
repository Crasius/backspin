---
paths:
  - "crates/bsp-gpu/**"
  - "crates/bsp-capture/**"
  - "crates/bsp-encode/**"
  - "crates/bsp-audio/**"
  - "crates/bsp-ring/**"
  - "crates/bsp-media/**"
  - "crates/bsp-engine/**"
  - "crates/bsp-recorder/**"
---

# Recording pipeline: real time, budgets, game impact

The recording path runs next to a game at up to 240 frames per second. Its first duty is to cost the game nothing it can feel; its second is to lose no frame of its own. The design is in `docs/architecture.md` (Pipeline). Rule ids are `PL-<nn>`; the Rust-level rules RS-ENG-01 to 03 in rule `crates` apply too.

## Threads and queues

**PL-01 Pipeline threads never block.** The capture callback, the video thread (pacer, conversion, encoder), the audio threads and the ring writer never sleep, wait on a lock another thread holds for longer than a copy, do file or pipe I/O, or call into the UI. Disk writes (long recording sink, clip save) run on their own writer threads fed by bounded queues.
- Why: a 144 Hz frame has 6.9 ms; one blocked wait drops frames, and a blocked audio thread glitches the track.
- Enforced by: `disallowed-methods` in `clippy.toml`, RL013, review.

**PL-02 Bounded queues with visible drops.** Every hand-over between pipeline threads is a bounded queue with its overflow policy in the module doc (video: drop the oldest unencoded frame; audio: never drop, size for the worst case and alarm). Every drop increments a counter that `bsp-engine` exposes in its statistics and the recorder's health state.
- Why: an invisible drop is a silent quality bug; a visible one is a number we can drive to zero.
- Enforced by: RS-ENG-03, review.

**PL-03 No allocation in steady state.** After warm-up, per-frame and per-packet work allocates nothing: textures come from a pool, packets go into the ring's arena, buffers are reused.
- Why: allocator contention and page faults are latency spikes next to the game.
- Enforced by: RS-ENG-02 tests for each step.

## Time

**PL-04 One clock.** Video frames (WGC `SystemRelativeTime`), audio buffers (WASAPI QPC positions), game events (arrival time) and hotkeys are all stamped in QPC ticks through the `bsp-model` clock. Container time bases are derived at the mux boundary only.
- Why: two clocks drift; one clock makes A/V sync and "clip the last 30 s" exact by construction.
- Enforced by: RS-ENG-01, RS-DO-04, the A/V offset check in the end-to-end test (rule `testing`).

**PL-05 Constant output frame rate.** WGC delivers frames only when the window changes and irregularly with VRR. A pacer turns them into the configured constant rate (duplicate the last frame or drop extras) before the encoder, and counts both.
- Why: editors, players and remux all assume a steady rate; a variable rate desyncs over long recordings.
- Enforced by: the pacer's must-tests (rule `testing`), the duplicated and dropped counters.

## GPU and CPU

**PL-06 Stay on the GPU.** One D3D11 device on the adapter that renders the game (chosen by LUID, never "adapter 0", which can be the iGPU). Capture, colour conversion (BGRA or FP16 to NV12 or P010) and encode share it; no full frame is read back to the CPU. Detectors get only the region statistics and bit masks the conversion pass reduces their HUD regions to, a few KB per tick (rule `detect`, DT-04).
- Why: a full 1440p frame read back costs PCIe bandwidth and a GPU sync point every frame; the conversion is microseconds on the GPU.
- Enforced by: review of every `Map` and `CopyResource` to a staging texture.

**PL-07 The game comes first.** The recorder process runs at below-normal CPU priority with its GPU scheduling class below normal; its pipeline threads run on CPU sets of the CCD without the 3D V-Cache when the CPU has one; the audio threads use MMCSS; the clip disk thread, and the recording writer once its file is finished, run in background processing mode; the idle tray process uses EcoQoS. Our own budgets:
- Game impact, measured with PresentMon on the reference scene with and without the recorder: average frame rate at most 1 % lower, 1 % low frame time at most 3 % worse.
- Recorder: zero dropped frames at 1440p 144 fps AV1 over 30 minutes; encoder queue depth at most 2; conversion GPU time under 0.3 ms per frame.
- Footprint: tray idle without a game under 40 MB working set and no CPU wake-ups beyond the game watcher's; replay buffer memory equal to its byte budget plus at most 64 MB.
- Why: the game's performance comes first and the recording loses no frame; numbers make it checkable.
- Enforced by: the game-impact check below; a change that misses a budget is not done, and changing a budget needs the maintainer (RS-AGENT-03).

## Robustness

**PL-08 Crash-safe recordings.** Long recordings write a container that stays playable when the process dies (fragmented MP4, one fragment per GOP); the replay buffer lives in the recorder process, never in the UI.
- Why: a crash or a power loss must cost seconds, not the session.
- Enforced by: the must-test that cuts a recording mid-write and reads it back (rule `testing`).

**PL-09 Health is visible.** The engine detects stuck frames (no new frame for N seconds while the game window is visible), single-colour frames (black capture), encoder errors and audio device loss, restarts the failing stage within a bounded time, and shows the state in the tray icon and the UI. It never stops recording silently.
- Why: a silent black recording is found only when the clip is needed.
- Enforced by: must-tests of the health state machine, review.

## Game-impact check
- Harness: PresentMon on the game's process, a fixed reference scene the maintainer chooses per game (a replay or a practice map), runs of 2 minutes without and with the recorder, three each, median per metric. The maintainer runs it, because agents never start games (rule `anticheat`, AC-08); agents prepare the command, read the CSVs and report the numbers.
- Synthetic stand-in for agents: the end-to-end pattern-window test (rule `testing`) with the GPU load generator (`BSP_E2E_GPU_LOAD=<rate>:<busy>`, `bsp_testkit::gpu::GpuLoad`) measures the recorder side (drops, queue depth, conversion time) and the load's own rate alone and next to the recorder, without a game. Under a load that keeps the GPU fully busy (`144:1`) WGC's delivery gaps break the check's duplicate/skip bound with or without our changes; judge drops, queue depth and the load's rate there.
- Several games at once: only the game in front runs its stages; the others are parked, and the park and the resume (a device, an encoder open, a WGC start) run on the control thread, never on a pipeline thread. So the steady state is one game's, measured as above with a second game parked behind, and a switch adds a burst, measured as the focused game's frame times after each tab-in, recorder on against off. The agents' stand-in is the two-game check (rule `testing`, End to end): the switch gap, drops and queue depth outside the gaps, and memory across the switches.
- The measurement lives in what makes it: `scripts/game-impact.ps1` and the end-to-end tests print each result with build, settings and numbers. A pipeline change quotes its numbers in its commit message.

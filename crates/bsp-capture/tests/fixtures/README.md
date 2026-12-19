# bsp-capture test fixtures

- `wgc_arrivals_60fps_240hz_loaded.txt`: the WGC arrival stamps (`SystemRelativeTime`) of one run of the engine's end-to-end check, in 100 ns units after the first arrival, one per line after the `#` header. The pacer regression test `recorded_arrivals_of_a_steady_60_fps_window_show_every_frame_once` (`src/pacer_tests.rs`) paces them. Recorded with a debug test build on a machine with a 240 Hz primary display, the machine at 73 to 88 % CPU load from a guarded CPU burner beside other builds:

  ```
  mkdir -p tmp/trace
  BSP_E2E_TRACE="$(pwd)/tmp/trace" cargo test -p bsp-engine e2e -- --ignored --test-threads=1 --nocapture
  ```

  then the `A` lines of `tmp/trace/engine.csv` (`A,seq,stamp,at`), each `stamp` less the first one. The run's own pacer repeated 26 slots and replaced 27 arrivals; the module doc of `bsp-engine`'s `e2e_tests.rs` describes the trace files.
- `wgc_arrivals_60fps_240hz_late_compositions.txt`: 744 stamps of the same check, taken the same way with `BSP_E2E_NO_DETECTOR=1`, while other builds ran (37 to 57 % CPU load). About six times a second a frame was stamped up to a period late and the next ones caught up half a period apart. The pacer without the catch-up repeated 60 slots and replaced 61 arrivals of this run; `recorded_arrivals_with_late_compositions_and_catch_ups_keep_their_frames` (`src/pacer_tests.rs`) paces them.

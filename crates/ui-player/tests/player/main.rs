//! The player end to end on bsp-media's fixtures: the decode thread, frame choice, seeks, steps,
//! scrubbing, the rates, the end, the widget's repaints, clips read from a byte source and clips of
//! two files, on a fake clock without sound (or with the null output, which plays nothing) and with
//! a recording surface (no audio device, no window on the user's screen). The video decodes on
//! bsp-decode's pattern backend; only the ignored `gpu` and `measure` tests use the GPU.
//!
//! Each module is `#[cfg(test)]` so the test exemptions in `clippy.toml` cover its helpers too.

#[cfg(test)]
mod codecs;
#[cfg(test)]
mod gpu;
#[cfg(test)]
mod measure_latency;
#[cfg(test)]
mod measure_rates;
#[cfg(test)]
mod playback;
#[cfg(test)]
mod rates;
#[cfg(test)]
mod renditions;
#[cfg(test)]
mod shared;
#[cfg(test)]
mod source;
#[cfg(test)]
mod support;
#[cfg(test)]
mod widget;

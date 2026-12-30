//! The decode seam end to end on bsp-media's synthetic fixture clips: the pattern backend's
//! contract and refusals (no GPU), and the ignored `gpu` tests on the real adapter, whose frames
//! match `FFmpeg`'s hashes bit for bit (`tests/fixtures/README.md`).
//!
//! Each module is `#[cfg(test)]` so the test exemptions in `clippy.toml` cover its helpers too.

#[cfg(test)]
mod d3d11;
#[cfg(test)]
mod gpu;
#[cfg(test)]
mod measure;
#[cfg(test)]
mod pattern;
#[cfg(test)]
mod support;

//! AMF's decoder on this machine's AMD adapter (ignored: `gpu`; run alone, `--ignored
//! --test-threads=1`, without game mode): every frame of each fixture codec matches `FFmpeg`'s
//! hash bit for bit, also after a seek's flush and after a drain in the middle; what the driver
//! refuses; a still per codec. The performance numbers are the unit test
//! `platform::amf::measure_tests`.
//!
//! The fixture clips and their hashes are the decode tests' (`tests/decode/support.rs`,
//! `tests/fixtures/README.md`). Each module is `#[cfg(test)]` so the test exemptions in
//! `clippy.toml` cover its helpers too.

#[cfg(test)]
mod gpu;
#[cfg(test)]
#[path = "../decode/support.rs"]
#[expect(dead_code, reason = "the decode tests' helpers; these tests hash bsp-media's frames")]
mod support;

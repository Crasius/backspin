//! Integration tests of bsp-media over the committed fixtures (`tests/fixtures/README.md`): the
//! clip and fragment writers, the reader, trims, the AAC decoder, the still recipe and probe for
//! AV1 and (module `nal`) for HEVC and H.264, plus the ignored checks against `ffprobe`. No video
//! is decoded: bsp-decode decodes the fixtures on the GPU.
//!
//! The counting allocator proves the fragment writer allocation-free after warm-up (RS-ENG-02).
//! Each module is `#[cfg(test)]` so the test exemptions in `clippy.toml` cover its helpers too.

#[global_allocator]
static ALLOCATOR: bsp_testkit::CountingAllocator = bsp_testkit::CountingAllocator;

#[cfg(test)]
mod clip;
#[cfg(test)]
mod decode;
#[cfg(test)]
mod ffprobe;
#[cfg(test)]
mod fragmented;
#[cfg(test)]
mod join;
#[cfg(test)]
mod nal;
mod resound;
#[cfg(test)]
mod trim;

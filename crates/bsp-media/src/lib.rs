//! Containers: our own MP4 code for clips and long recordings, a reader for both,
//! lossless frame-exact trims, the codec configurations, the decoded picture in memory and the
//! recipe of a clip's stills. No video decoder: every video frame is decoded by the graphics card
//! through its vendor's SDK (`bsp-decode`).
//!
//! - Model ([`track`]): one video track (AV1, HEVC or H.264) and up to three AAC tracks
//!   per file; samples carry track ticks, and QPC time becomes ticks only here (PL-04).
//! - Writers ([`write`](mod@write)): [`ClipWriter`] writes a fast-start MP4 (`moov` before `mdat`) from
//!   samples in memory, [`SourcedClip`] the same from samples a [`SampleSource`] lends one at a
//!   time (the replay ring's snapshots, whose blocks may be on the SSD);
//!   [`FragmentWriter`] writes a fragmented MP4, one fragment per GOP, playable after a crash
//!   (PL-08). They store AV1 without temporal delimiters (a [`SourcedClip`]'s source lends them
//!   stripped), take HEVC and H.264 as MP4 samples ([`codec::sample_of`]) and write edit
//!   lists that hide the audio priming.
//! - Reader ([`read`]): [`Mp4File`] opens both layouts into sample tables and reads samples on
//!   demand; truncated and garbage input ends in typed errors ([`MediaError`]).
//! - A clip that comes in parts ([`held`]): the map of what is here and the source that plays from
//!   the files the parts lie in.
//! - [`trim`](mod@trim): from the keyframe before the in point, with an edit list that starts presentation
//!   exactly at the in frame and ends after the out frame; audio cut to match.
//! - [`decode`]: AAC through symphonia, and [`Frame`], the picture a GPU decoder hands over.
//! - [`sound`]: a sound track as samples to work on, for an add-on that changes a voice.
//! - [`still`]: which frames a still and a film strip show, their size and their conversion to RGBA;
//!   [`probe()`] for library scans.
//!
//! The crate has no `unsafe` code.

pub mod codec;
pub mod decode;
mod edit;
mod error;
pub mod held;
pub mod probe;
pub mod read;
pub mod sound;
pub mod still;
#[cfg(any(test, feature = "test-support"))]
#[expect(
    clippy::unwrap_used,
    reason = "test support: a broken fixture fails the test that reads it"
)]
pub mod test_support;
pub mod track;
pub mod trim;
pub mod write;

mod boxes;

pub use codec::av1::Av1Config;
pub use codec::nal::NalConfig;
pub use codec::{PictureInfo, VideoConfig};
pub use decode::{AudioDecoder, Frame, Plane, PlaneRef};
pub use edit::Edit;
pub use error::{MediaError, Result};
pub use probe::{ClipProbe, probe};
pub use read::{
    ByteSource, FileSource, FrameData, Layout, Mp4File, SampleInfo, SourceIdentity, Track,
};
pub use still::{RgbaImage, box_means};
pub use track::{AudioSpec, MediaTime, Sample, TrackSpec, VideoSpec};
pub use trim::{TrimReport, Trimmer, trim};
pub use write::{
    ClipSummary, ClipTrack, ClipWriter, Durability, FragmentWriter, RecordingSummary, SampleMeta,
    SampleSource, SourcedClip, SourcedTrack, TrackSummary, Window,
};

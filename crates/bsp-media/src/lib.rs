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
//! - [`trim`](mod@trim): from the keyframe before the in point, with an edit list that starts presentation
//!   exactly at the in frame and ends after the out frame; audio cut to match.
//! - [`join`](mod@join): parts of several clips one after another, without re-encoding.
//! - [`decode`]: AAC through symphonia, and [`Frame`], the picture a GPU decoder hands over.
//! - [`thumbnail`](mod@thumbnail): which frames a still and a film strip show and their
//!   conversion to RGBA, on the caller's decoder ([`StillDecoder`]); [`probe()`] for library
//!   scans.
//!
//! The crate has no `unsafe` code.

pub mod codec;
pub mod decode;
mod edit;
mod error;
pub mod join;
pub mod probe;
pub mod read;
pub mod resound;
#[cfg(any(test, feature = "test-support"))]
#[expect(
    clippy::unwrap_used,
    reason = "test support: a broken fixture fails the test that reads it"
)]
pub mod test_support;
pub mod thumbnail;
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
pub use join::{JoinReport, Part, Placed, join};
pub use probe::{ClipProbe, probe};
pub use read::{ByteSource, FileSource, Layout, Mp4File, SampleInfo, SourceIdentity, Track};
pub use resound::{Sound, resound, sound};
pub use thumbnail::{
    RgbaImage, StillDecoder, box_means, filmstrip_from, filmstrip_with, thumbnail_with,
};
pub use track::{AudioSpec, MediaTime, Sample, TrackSpec, VideoSpec};
pub use trim::{TrimReport, Trimmer, trim};
pub use write::{
    ClipSummary, ClipTrack, ClipWriter, Durability, FragmentWriter, RecordingSummary, SampleMeta,
    SampleSource, SourcedClip, SourcedTrack, TrackSummary, Window,
};

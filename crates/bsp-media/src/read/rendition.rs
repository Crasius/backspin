//! [`Rendition::probe`]: whether the player plays one rendition of a platform's video, from the
//! rendition's head alone (`ftyp` and `moov`, a DASH manifest's `initRange`), and if not, why
//! ([`Refusal`]), so an add-on picks another before it serves one.
//!
//! - **What plays.** One track a file, in MP4: video in AV1, H.264 or HEVC with 8 bits a sample
//!   and 4:2:0 chroma, which the graphics card's decoder takes where it takes the codec
//!   and the player shows in its own colours; or AAC sound (symphonia's decoder).
//! - **What does not.** WebM (VP9 and Opus renditions); any other codec, by its sample entry's
//!   code; 10 and 12 bits a sample (HDR renditions: the player shows SDR only and has no tone
//!   mapping); 4:2:2, 4:4:4 (a hardware decoder at best) and monochrome;
//!   a file of no track or of several (a muxed file is not a rendition).
//! - **No reads.** It takes the bytes the add-on fetched; the same bytes open the file later.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::fmt;

use bsp_model::clip::VideoCodec;

use crate::boxes::{FourCc, Reader, children, parse_header};
use crate::codec::PictureInfo;
use crate::codec::av1::Chroma;
use crate::read::moov::parse_moov;
use crate::track::TrackSpec;

/// The first bytes of a Matroska or WebM file (the EBML header's id).
const EBML: [u8; 4] = [0x1A, 0x45, 0xDF, 0xA3];

/// One rendition the player plays (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rendition {
    Video { codec: VideoCodec, width: u32, height: u32, timescale: u32 },
    Audio { sample_rate: u32, channels: u8 },
}

/// Why the player does not play a rendition (module doc); [`fmt::Display`] says it in a
/// sentence an add-on can log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A WebM file.
    WebM,
    /// Neither MP4 nor WebM, or an MP4 without a `moov` in the bytes given.
    NotMp4,
    /// A codec the player does not decode, by its sample entry's code (`vp09`, `Opus`, `ec-3`).
    Codec(FourCc),
    /// More than 8 bits a sample.
    BitDepth(u8),
    /// Chroma other than 4:2:0.
    Chroma,
    /// No track, or more than one.
    Tracks(usize),
    /// The head does not parse: what the reader said.
    Damaged(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WebM => f.write_str("a WebM file; the player reads MP4 only"),
            Self::NotMp4 => f.write_str("no MP4 header in the rendition's first bytes"),
            Self::Codec(code) => {
                write!(
                    f,
                    "the codec {} is not one the player decodes",
                    String::from_utf8_lossy(code)
                )
            }
            Self::BitDepth(bits) => {
                write!(f, "{bits} bits a sample (HDR); the player shows 8-bit pictures only")
            }
            Self::Chroma => f.write_str("a chroma format other than 4:2:0"),
            Self::Tracks(count) => write!(f, "{count} tracks; a rendition has one"),
            Self::Damaged(why) => write!(f, "the rendition's header is damaged: {why}"),
        }
    }
}

impl std::error::Error for Refusal {}

impl Rendition {
    /// What the rendition whose first bytes are `head` holds (module doc). `head` must hold its
    /// `moov`; anything after it is not read.
    pub fn probe(head: &[u8]) -> Result<Self, Refusal> {
        if head.starts_with(&EBML) {
            return Err(Refusal::WebM);
        }
        let moov = top_level_moov(head)?;
        let entries = sample_entries(moov).map_err(|error| Refusal::Damaged(error.to_string()))?;
        let [code] = *entries.as_slice() else { return Err(Refusal::Tracks(entries.len())) };
        let movie = parse_moov(moov).map_err(|error| Refusal::Damaged(error.to_string()))?;
        let Some(track) = movie.tracks.first() else { return Err(Refusal::Codec(code)) };
        match &track.spec {
            TrackSpec::Video(video) => {
                let info = video.config.info();
                picture_refusal(&info).map_or(Ok(()), Err)?;
                Ok(Self::Video {
                    codec: video.config.codec(),
                    width: video.width,
                    height: video.height,
                    timescale: video.timescale,
                })
            }
            TrackSpec::Audio(audio) => {
                Ok(Self::Audio { sample_rate: audio.sample_rate(), channels: audio.channels() })
            }
        }
    }
}

/// Why the player does not show pictures of `info`, if it does not (module doc).
pub(super) fn picture_refusal(info: &PictureInfo) -> Option<Refusal> {
    if info.bit_depth > 8 {
        return Some(Refusal::BitDepth(info.bit_depth));
    }
    (info.chroma != Chroma::Yuv420).then_some(Refusal::Chroma)
}

/// The body of the first top-level `moov` in `head`.
fn top_level_moov(head: &[u8]) -> Result<&[u8], Refusal> {
    let mut at = 0_usize;
    let mut first = true;
    while let Some(rest) = head.get(at..).filter(|rest| rest.len() >= 8) {
        let header = parse_header(&mut Reader::new(rest)).map_err(|_| Refusal::NotMp4)?;
        if first && &header.kind != b"ftyp" && &header.kind != b"moov" {
            return Err(Refusal::NotMp4);
        }
        first = false;
        let size =
            header.size.map_or(rest.len(), |size| usize::try_from(size).unwrap_or(usize::MAX));
        let body = rest.get(usize::from(header.header_len)..size);
        if &header.kind == b"moov" {
            return body.ok_or_else(|| Refusal::Damaged("the moov is cut short".to_owned()));
        }
        at = at.saturating_add(size);
    }
    Err(Refusal::NotMp4)
}

/// The code of the first sample entry of every `trak` in a `moov` body.
fn sample_entries(moov: &[u8]) -> crate::error::Result<Vec<FourCc>> {
    let mut codes = Vec::new();
    for child in children(moov) {
        let (kind, trak) = child?;
        if &kind != b"trak" {
            continue;
        }
        let stsd = descend(trak, &[*b"mdia", *b"minf", *b"stbl", *b"stsd"])?;
        let mut r = Reader::new(stsd);
        r.full_header()?;
        r.u32()?; // entry_count
        codes.push(parse_header(&mut r)?.kind);
    }
    Ok(codes)
}

/// The body of the box at `path` below `body`.
fn descend<'a>(mut body: &'a [u8], path: &[FourCc]) -> crate::error::Result<&'a [u8]> {
    for step in path {
        let mut found = None;
        for child in children(body) {
            let (kind, inner) = child?;
            if kind == *step {
                found = Some(inner);
                break;
            }
        }
        body = found.ok_or(crate::error::MediaError::Malformed("trak without a sample entry"))?;
    }
    Ok(body)
}

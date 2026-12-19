//! `ftyp` and `moov` for both layouts (ISO/IEC 14496-12, 8.2 to 8.8): a clip's `moov` with full
//! sample tables, or a fragmented recording's init segment with empty tables and `mvex`.
//!
//! Every box whose time fields may need patching is version 1 (64-bit durations), and the
//! writer returns the offsets of those fields ([`Patches`]) so a finished recording can write its
//! real durations into the init segment in place.

use bsp_model::clip::AudioTrackKind;

use crate::boxes::BoxBuf;
use crate::edit::Edit;
use crate::error::Result;
use crate::track::TrackSpec;
use crate::write::sample_entry::{write_mp4a, write_video};

/// `und`, packed ISO 639-2 (three 5-bit letters, each minus 0x60).
const LANGUAGE_UND: u16 = 0x55C4;
const MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

/// The `hdlr` names that carry an audio track's kind through the file (the reader maps them
/// back). Names, not the UI labels, so a relabelled UI never breaks old files.
pub(crate) const AUDIO_HANDLERS: [(AudioTrackKind, &str); 3] = [
    (AudioTrackKind::Game, "Game audio"),
    (AudioTrackKind::System, "Other apps audio"),
    (AudioTrackKind::Microphone, "Microphone"),
];

pub(crate) struct MovieHeader {
    pub timescale: u32,
    pub duration: u64,
    /// Seconds since 1904-01-01 UTC, 0 when unknown.
    pub created: u64,
}

pub(crate) struct TrackBox<'a> {
    pub id: u32,
    pub spec: &'a TrackSpec,
    pub edit: Edit,
    /// Track ticks of all samples.
    pub media_duration: u64,
    /// `None` writes empty tables (a fragmented init segment).
    pub tables: Option<SampleTables<'a>>,
    /// The first track of its kind plays by default; the others are in the movie but disabled.
    pub enabled: bool,
}

pub(crate) struct SampleTables<'a> {
    pub durations: &'a [u32],
    pub sizes: &'a [u32],
    /// 1-based numbers of the sync samples; `None` when every sample is one (audio).
    pub sync: Option<&'a [u32]>,
    /// Samples per chunk, in chunk order.
    pub chunk_counts: &'a [u32],
    pub chunk_offsets: &'a [u64],
}

/// Byte offsets of the 64-bit duration fields in the written buffer.
/// Each field names the box whose duration sits at that offset.
pub(crate) struct Patches {
    pub mvhd: usize,
    pub mehd: Option<usize>,
    pub tracks: Vec<TrackPatch>,
}

pub(crate) struct TrackPatch {
    pub tkhd: usize,
    pub mdhd: usize,
    /// The normal edit's `segment_duration`.
    pub elst: usize,
}

pub(crate) fn write_ftyp(out: &mut BoxBuf) -> Result<()> {
    let ftyp = out.open(*b"ftyp");
    out.bytes(b"isom");
    out.u32(0x200);
    for brand in [b"isom", b"iso6", b"av01", b"mp41"] {
        out.bytes(brand);
    }
    out.close(ftyp)
}

#[expect(clippy::similar_names, reason = "the bindings are named after the box types they open")]
pub(crate) fn write_moov(
    out: &mut BoxBuf,
    movie: &MovieHeader,
    tracks: &[TrackBox<'_>],
    fragmented: bool,
) -> Result<Patches> {
    let moov = out.open(*b"moov");
    let mvhd = out.open_full(*b"mvhd", 1, 0);
    out.u64(movie.created);
    out.u64(movie.created);
    out.u32(movie.timescale);
    let mvhd_duration = out.len();
    out.u64(movie.duration);
    out.u32(0x0001_0000); // rate 1.0
    out.u16(0x0100); // volume 1.0
    out.zeros(10); // reserved
    write_matrix(out);
    out.zeros(24); // pre_defined
    out.u32(tracks.iter().map(|t| t.id).max().unwrap_or(0).saturating_add(1));
    out.close(mvhd)?;
    let mut patches = Vec::with_capacity(tracks.len());
    for track in tracks {
        patches.push(write_trak(out, movie, track)?);
    }
    let mut mehd_duration = None;
    if fragmented {
        let mvex = out.open(*b"mvex");
        let mehd = out.open_full(*b"mehd", 1, 0);
        mehd_duration = Some(out.len());
        out.u64(movie.duration);
        out.close(mehd)?;
        for track in tracks {
            let trex = out.open_full(*b"trex", 0, 0);
            out.u32(track.id);
            out.u32(1); // default_sample_description_index
            out.zeros(12); // default duration, size and flags: every trun carries its own
            out.close(trex)?;
        }
        out.close(mvex)?;
    }
    out.close(moov)?;
    Ok(Patches { mvhd: mvhd_duration, mehd: mehd_duration, tracks: patches })
}

fn write_matrix(out: &mut BoxBuf) {
    for value in MATRIX {
        out.u32(value);
    }
}

#[expect(clippy::similar_names, reason = "the bindings are named after the box types they open")]
fn write_trak(out: &mut BoxBuf, movie: &MovieHeader, track: &TrackBox<'_>) -> Result<TrackPatch> {
    let trak = out.open(*b"trak");
    let flags = if track.enabled { 0x03 } else { 0x02 }; // enabled, in movie
    let tkhd = out.open_full(*b"tkhd", 1, flags);
    out.u64(movie.created);
    out.u64(movie.created);
    out.u32(track.id);
    out.u32(0); // reserved
    let tkhd_duration = out.len();
    out.u64(track.edit.empty.saturating_add(track.edit.duration));
    out.zeros(8); // reserved
    out.u16(0); // layer
    match track.spec {
        TrackSpec::Video(v) => {
            out.u16(0); // alternate_group
            out.u16(0); // volume
            out.u16(0); // reserved
            write_matrix(out);
            out.u32(v.width << 16);
            out.u32(v.height << 16);
        }
        TrackSpec::Audio(_) => {
            out.u16(1); // alternate_group: the audio tracks are alternatives to players
            out.u16(0x0100);
            out.u16(0);
            write_matrix(out);
            out.zeros(8);
        }
    }
    out.close(tkhd)?;
    let elst_duration = write_edts(out, &track.edit)?;
    let mdhd_duration = write_mdia(out, track)?;
    out.close(trak)?;
    Ok(TrackPatch { tkhd: tkhd_duration, mdhd: mdhd_duration, elst: elst_duration })
}

/// Writes `edts` and returns the offset of the normal edit's `segment_duration`.
fn write_edts(out: &mut BoxBuf, edit: &Edit) -> Result<usize> {
    let edts = out.open(*b"edts");
    let elst = out.open_full(*b"elst", 1, 0);
    out.u32(if edit.empty > 0 { 2 } else { 1 });
    if edit.empty > 0 {
        out.u64(edit.empty);
        out.i64(-1); // empty edit
        out.u32(0x0001_0000); // rate 1.0
    }
    let duration = out.len();
    out.u64(edit.duration);
    out.i64(edit.media_time);
    out.u32(0x0001_0000);
    out.close(elst)?;
    out.close(edts)?;
    Ok(duration)
}

/// Writes `mdia` and returns the offset of `mdhd`'s duration.
fn write_mdia(out: &mut BoxBuf, track: &TrackBox<'_>) -> Result<usize> {
    let mdia = out.open(*b"mdia");
    let mdhd = out.open_full(*b"mdhd", 1, 0);
    out.zeros(16); // creation and modification time
    out.u32(track.spec.timescale());
    let mdhd_duration = out.len();
    out.u64(track.media_duration);
    out.u16(LANGUAGE_UND);
    out.u16(0);
    out.close(mdhd)?;
    let (handler, name) = match track.spec {
        TrackSpec::Video(_) => (*b"vide", "Video"),
        TrackSpec::Audio(a) => {
            let name =
                AUDIO_HANDLERS.iter().find(|(k, _)| *k == a.kind).map_or("Audio", |(_, n)| n);
            (*b"soun", name)
        }
    };
    let hdlr = out.open_full(*b"hdlr", 0, 0);
    out.u32(0);
    out.bytes(&handler);
    out.zeros(12);
    out.bytes(name.as_bytes());
    out.u8(0);
    out.close(hdlr)?;
    let minf = out.open(*b"minf");
    if track.spec.is_video() {
        let vmhd = out.open_full(*b"vmhd", 0, 1);
        out.zeros(8); // graphicsmode, opcolor
        out.close(vmhd)?;
    } else {
        let smhd = out.open_full(*b"smhd", 0, 0);
        out.zeros(4); // balance, reserved
        out.close(smhd)?;
    }
    let dinf = out.open(*b"dinf");
    let dref = out.open_full(*b"dref", 0, 0);
    out.u32(1);
    let url = out.open_full(*b"url ", 0, 1); // media in this file
    out.close(url)?;
    out.close(dref)?;
    out.close(dinf)?;
    write_stbl(out, track)?;
    out.close(minf)?;
    out.close(mdia)?;
    Ok(mdhd_duration)
}

#[expect(clippy::similar_names, reason = "the bindings are named after the box types they open")]
fn write_stbl(out: &mut BoxBuf, track: &TrackBox<'_>) -> Result<()> {
    let stbl = out.open(*b"stbl");
    let stsd = out.open_full(*b"stsd", 0, 0);
    out.u32(1);
    match track.spec {
        TrackSpec::Video(v) => write_video(out, v)?,
        TrackSpec::Audio(a) => write_mp4a(out, a)?,
    }
    out.close(stsd)?;
    let empty = SampleTables {
        durations: &[],
        sizes: &[],
        sync: None,
        chunk_counts: &[],
        chunk_offsets: &[],
    };
    let tables = track.tables.as_ref().unwrap_or(&empty);
    write_run_lengths(out, *b"stts", tables.durations, |out, count, delta| {
        out.u32(count);
        out.u32(delta);
    })?;
    if let Some(sync) = tables.sync {
        let stss = out.open_full(*b"stss", 0, 0);
        out.u32(u32::try_from(sync.len()).unwrap_or(u32::MAX));
        for number in sync {
            out.u32(*number);
        }
        out.close(stss)?;
    }
    write_stsc(out, tables.chunk_counts)?;
    let stsz = out.open_full(*b"stsz", 0, 0);
    out.u32(0); // sizes follow per sample
    out.u32(u32::try_from(tables.sizes.len()).unwrap_or(u32::MAX));
    for size in tables.sizes {
        out.u32(*size);
    }
    out.close(stsz)?;
    let co64 = out.open_full(*b"co64", 0, 0);
    out.u32(u32::try_from(tables.chunk_offsets.len()).unwrap_or(u32::MAX));
    for offset in tables.chunk_offsets {
        out.u64(*offset);
    }
    out.close(co64)?;
    out.close(stbl)
}

/// A table of `(count, value)` runs of equal consecutive values.
fn write_run_lengths(
    out: &mut BoxBuf,
    kind: [u8; 4],
    values: &[u32],
    mut entry: impl FnMut(&mut BoxBuf, u32, u32),
) -> Result<()> {
    let table = out.open_full(kind, 0, 0);
    let count_at = out.len();
    out.u32(0);
    let mut entries: u32 = 0;
    let mut iter = values.iter().copied().peekable();
    while let Some(value) = iter.next() {
        let mut run: u32 = 1;
        while iter.next_if_eq(&value).is_some() {
            run += 1;
        }
        entry(out, run, value);
        entries += 1;
    }
    out.patch_u32(count_at, entries)?;
    out.close(table)
}

/// `stsc`: one entry each time the samples-per-chunk count changes.
fn write_stsc(out: &mut BoxBuf, chunk_counts: &[u32]) -> Result<()> {
    let stsc = out.open_full(*b"stsc", 0, 0);
    let count_at = out.len();
    out.u32(0);
    let mut entries: u32 = 0;
    let mut previous = None;
    for (index, count) in chunk_counts.iter().enumerate() {
        if previous != Some(*count) {
            out.u32(u32::try_from(index + 1).unwrap_or(u32::MAX)); // first_chunk, 1-based
            out.u32(*count);
            out.u32(1); // sample_description_index
            entries += 1;
            previous = Some(*count);
        }
    }
    out.patch_u32(count_at, entries)?;
    out.close(stsc)
}

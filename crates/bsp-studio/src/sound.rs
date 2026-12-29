//! A clip's sound, read and written in stretches: an add-on reads a track piece by piece, gives
//! back what it made of it, and has a copy of the clip written with it.
//!
//! What it gives back is kept in a file of samples until the copy is made ([`Changed`]). The
//! stretches may come in any order, and a later one replaces an earlier one. Where the add-on
//! wrote nothing the track keeps its own sound.

use std::fs::File;
use std::io::{Seek as _, SeekFrom, Write as _};
use std::sync::{Arc, Mutex, PoisonError};

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::op::{Fault, FaultKind, Samples, Track};
use bsp_media::sound::SoundReader;
use bsp_model::clip::AudioTrackKind;
use bsp_model::media_job::{MediaJob, ResoundJob};
use bsp_store::library::ClipEntry;

use crate::made::copied;
use crate::{Result, Scratch, Studio, Work, failed, fault};

/// The most samples one read gives: some twenty seconds, 4 MB.
const MOST: u32 = 1 << 20;
/// A sample's bytes.
const WIDTH: u64 = 4;

/// Whose change it is: the add-on, the clip and its track.
pub(crate) type Key = (String, ClipId, Track);

/// What an add-on wrote so far.
pub(crate) struct Changed {
    /// The file of samples; it goes with this.
    file: Scratch,
    open: File,
    /// The samples of the whole track.
    total: u64,
    /// The stretches written: from, to; in order, none touching another.
    written: Vec<(u64, u64)>,
}

/// Its name in a clip's file, when it is one this version records.
pub(crate) const fn kind(track: Track) -> Option<AudioTrackKind> {
    Some(match track {
        Track::Game => AudioTrackKind::Game,
        Track::Others => AudioTrackKind::System,
        Track::Microphone => AudioTrackKind::Microphone,
        Track::Newer => return None,
    })
}

fn unheard(error: &dyn std::fmt::Display) -> Fault {
    failed("The clip's sound", error)
}

pub(crate) fn no_track() -> Fault {
    fault(FaultKind::Missing, "The clip has no such track")
}

fn reader(clip: &ClipEntry, track: Track) -> Result<Option<SoundReader>> {
    let kind = kind(track).ok_or_else(no_track)?;
    SoundReader::open(&clip.video_path, kind).map_err(|error| unheard(&error))
}

fn bytes(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|sample| sample.to_le_bytes()).collect()
}

/// `written` with the stretch `from` to `to`.
fn joined(mut written: Vec<(u64, u64)>, new: (u64, u64)) -> Vec<(u64, u64)> {
    written.push(new);
    written.sort_unstable();
    let mut all: Vec<(u64, u64)> = Vec::with_capacity(written.len());
    for (from, to) in written {
        match all.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => all.push((from, to)),
        }
    }
    all
}

impl Changed {
    fn write(&mut self, from: u64, samples: &[u8]) -> std::io::Result<()> {
        self.open.seek(SeekFrom::Start(from * WIDTH))?;
        self.open.write_all(samples)
    }

    /// Fills what the add-on left out with the track's own sound, so the file holds all of it.
    fn complete(&mut self, reader: &mut SoundReader) -> Result {
        let mut own = vec![0.0; 48_000];
        let mut from = 0;
        for (next, to) in self.written.clone().into_iter().chain([(self.total, self.total)]) {
            while from < next {
                let count = usize::try_from(next - from).unwrap_or(usize::MAX).min(own.len());
                let block = own.get_mut(..count).unwrap_or_default();
                reader.read(from, block).map_err(|error| unheard(&error))?;
                let block = bytes(block);
                self.write(from, &block).map_err(|error| unheard(&error))?;
                from += count as u64;
            }
            from = to;
        }
        self.open.flush().map_err(|error| unheard(&error))
    }
}

/// `count` samples from `from`; fewer at the track's end, and none with a total of 0 when the
/// clip has no such track.
pub(crate) fn read(
    studio: &Studio,
    (clip, track): (ClipId, Track),
    from: u64,
    count: u32,
) -> Result<Samples> {
    let Some(mut reader) = reader(&studio.library.clip(clip)?, track)? else {
        return Ok(Samples::default());
    };
    let total = reader.total();
    let left = usize::try_from(total.saturating_sub(from)).unwrap_or(usize::MAX);
    let mut samples = vec![0.0; left.min(count.min(MOST) as usize)];
    reader.read(from, &mut samples).map_err(|error| unheard(&error))?;
    Ok(Samples { data: Blob(bytes(&samples)), total })
}

pub(crate) fn write(studio: &Studio, key: Key, from: u64, samples: &Samples) -> Result {
    let changed = match changed(studio, &key) {
        Some(known) => known,
        None => begun(studio, key)?,
    };
    let mut changed = changed.lock().unwrap_or_else(PoisonError::into_inner);
    let left = usize::try_from(changed.total.saturating_sub(from)).unwrap_or(usize::MAX);
    let (whole, rest) = samples.data.0.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(fault(FaultKind::Failed, "A sample has four bytes"));
    }
    let count = whole.len().min(left);
    if count == 0 {
        return Ok(());
    }
    let own = whole.get(..count).unwrap_or_default().as_flattened();
    changed.write(from, own).map_err(|error| unheard(&error))?;
    let written = std::mem::take(&mut changed.written);
    changed.written = joined(written, (from, from + count as u64));
    Ok(())
}

/// The first writing of a track: its file, still empty.
fn begun(studio: &Studio, key: Key) -> Result<Arc<Mutex<Changed>>> {
    let (addon, clip, track) = &key;
    let reader = reader(&studio.library.clip(*clip)?, *track)?.ok_or_else(no_track)?;
    // One at a time, and as long as the track from the start, so each sees the room others take.
    let mut sounds = studio.sounds.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = sounds.get(&key) {
        return Ok(Arc::clone(known));
    }
    let (total, length) = (reader.total(), reader.total().saturating_mul(WIDTH));
    studio.has_room(addon, length)?;
    let file = studio.scratch(addon, "sound")?;
    let open = File::create(&file.0).map_err(|error| unheard(&error))?;
    open.set_len(length).map_err(|error| unheard(&error))?;
    let new = Arc::new(Mutex::new(Changed { file, open, total, written: Vec::new() }));
    sounds.insert(key, Arc::clone(&new));
    Ok(new)
}

fn changed(studio: &Studio, key: &Key) -> Option<Arc<Mutex<Changed>>> {
    let sounds = studio.sounds.lock().unwrap_or_else(PoisonError::into_inner);
    sounds.get(key).map(Arc::clone)
}

/// Makes the copy with what was written; its id. What was written goes with it, or stays for
/// another try when no copy came of it.
pub(crate) fn copy(
    studio: &Studio,
    (clip, track): (ClipId, Track),
    title: &str,
    work: Work<'_>,
) -> Result<ClipId> {
    let key = (work.addon.to_owned(), clip, track);
    let changed = changed(studio, &key)
        .ok_or_else(|| fault(FaultKind::Failed, "Nothing was written for this track"))?;
    let clip = studio.library.clip(clip)?;
    let mut changed = changed.lock().unwrap_or_else(PoisonError::into_inner);
    let kind = kind(track).ok_or_else(no_track)?;
    let mut own = reader(&clip, track)?.ok_or_else(no_track)?;
    changed.complete(&mut own)?;
    drop(own);
    let job = |destination: &std::path::Path| {
        MediaJob::Resound(ResoundJob {
            source: clip.video_path.clone(),
            destination: destination.to_path_buf(),
            track: kind,
            sound: changed.file.0.clone(),
        })
    };
    let made = copied(studio, &clip, title, job, work)?;
    studio.sounds.lock().unwrap_or_else(PoisonError::into_inner).remove(&key);
    Ok(made)
}

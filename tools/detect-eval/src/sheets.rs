//! Contact sheets for the review of a run: one tile per miss, false alarm, detection and event
//! the dead-state rule dropped, the region's crop scaled to at most [`TILE_MAX_W`] pixels wide,
//! 0.3 s after the event's time (the banner is readable by then; an event in the clip's last
//! frames shows its own frame). The width cap keeps a wide region's sheet small without
//! shrinking a narrow region's small text below legibility. Tiles carry no caption;
//! `report.json` lists every sheet's tiles in order.
//! Each tile decodes one frame with its own short ffmpeg run, so a sheet costs a few seconds and
//! the run keeps no frames in memory. The sheets of an earlier run into the same folder are
//! removed first, so the folder holds exactly the sheets `report.json` lists.

use std::fs;
use std::path::Path;

use bsp_model::detect::RegionSpec;
use image::{RgbImage, imageops};

use crate::clip;
use crate::report::{ClipReport, Sheet, Tile};

const PREFIXES: [&str; 4] = ["misses", "false_alarms", "detections", "suppressed"];
const COLUMNS: u32 = 3;
const TILES_PER_SHEET: usize = 24;
/// Seconds after the event time, when the banner is fully faded in.
const READABLE_AFTER_S: f64 = 0.3;
/// The widest tile in pixels.
const TILE_MAX_W: u32 = 768;

/// Writes the sheets of misses, false alarms, all detections and the dropped events; returns
/// their tile lists.
pub fn write_all(
    out: &Path,
    clips_dir: &Path,
    region: &RegionSpec,
    clips: &[ClipReport],
) -> Result<Vec<Sheet>, String> {
    let tile = |clip: &ClipReport, time_s, kind, what| Tile {
        clip: clip.clip.clone(),
        time_s,
        kind,
        what,
    };
    let misses: Vec<Tile> = clips
        .iter()
        .flat_map(|c| c.misses.iter().map(move |l| tile(c, l.time_s, l.kind.clone(), "miss")))
        .collect();
    let false_alarms: Vec<Tile> = clips
        .iter()
        .flat_map(|c| {
            c.false_alarms.iter().map(move |d| tile(c, d.time_s, d.kind.clone(), "false alarm"))
        })
        .collect();
    let detections: Vec<Tile> = clips
        .iter()
        .flat_map(|c| {
            c.detections.iter().map(move |d| tile(c, d.time_s, d.kind.clone(), "detection"))
        })
        .collect();
    let suppressed: Vec<Tile> = clips
        .iter()
        .flat_map(|c| {
            c.suppressed.iter().map(move |d| tile(c, d.time_s, d.kind.clone(), "suppressed"))
        })
        .collect();
    remove_old(out)?;
    let mut sheets = Vec::new();
    let all = [misses, false_alarms, detections, suppressed];
    for (prefix, tiles) in PREFIXES.into_iter().zip(all) {
        for (n, chunk) in tiles.chunks(TILES_PER_SHEET).enumerate() {
            let file = format!("{prefix}_{n:02}.png");
            write_sheet(&out.join(&file), clips_dir, region, chunk)?;
            sheets.push(Sheet { file, tiles: chunk.to_vec() });
        }
    }
    Ok(sheets)
}

/// Deletes `<prefix>_NN.png` files of an earlier run in `out`.
pub fn remove_old(out: &Path) -> Result<(), String> {
    let Ok(entries) = fs::read_dir(out) else { return Ok(()) };
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let old = name.strip_suffix(".png").is_some_and(|stem| {
            PREFIXES.iter().any(|prefix| {
                stem.strip_prefix(prefix)
                    .and_then(|rest| rest.strip_prefix('_'))
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            })
        });
        if old {
            fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

fn write_sheet(
    path: &Path,
    clips_dir: &Path,
    region: &RegionSpec,
    tiles: &[Tile],
) -> Result<(), String> {
    let mut images = Vec::with_capacity(tiles.len());
    for tile in tiles {
        images.push(decode_tile(&clips_dir.join(&tile.clip), region, tile.time_s)?);
    }
    let (w, h) = images.first().map_or((1, 1), |i| (i.width(), i.height()));
    let rows = u32::try_from(images.len()).unwrap_or(0).div_ceil(COLUMNS).max(1);
    let mut sheet = RgbImage::new(w * COLUMNS, h * rows);
    for (i, image) in (0_u32..).zip(&images) {
        imageops::replace(
            &mut sheet,
            image,
            i64::from(i % COLUMNS * w),
            i64::from(i / COLUMNS * h),
        );
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    sheet.save(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The region of the frame [`READABLE_AFTER_S`] after the event at `time_s`, at most
/// [`TILE_MAX_W`] wide. A clip that ends before that frame gives the event's own: the detector
/// ticked on it, so it exists.
fn decode_tile(path: &Path, region: &RegionSpec, time_s: f64) -> Result<RgbImage, String> {
    let frame = clip::frame_at(path, region, time_s + READABLE_AFTER_S)
        .or_else(|_past_the_end| clip::frame_at(path, region, time_s))?;
    let (width, height) = (frame.width, frame.height);
    let full = RgbImage::from_raw(width, height, frame.rgb).ok_or("frame size mismatch")?;
    if width <= TILE_MAX_W {
        return Ok(full);
    }
    let scaled = u64::from(height) * u64::from(TILE_MAX_W) / u64::from(width);
    let tile_h = u32::try_from(scaled).unwrap_or(height).max(1);
    Ok(imageops::resize(&full, TILE_MAX_W, tile_h, imageops::FilterType::Triangle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_earlier_runs_sheets_are_removed_and_nothing_else() {
        // Regression: a re-run into the same folder left the misses sheet of the run before,
        // which report.json no longer listed.
        let out = std::env::temp_dir().join(format!("detect-eval-sheets-{}", std::process::id()));
        fs::create_dir_all(&out).unwrap();
        let names = [
            "misses_00.png",
            "detections_12.png",
            "false_alarms_01.png",
            "suppressed_00.png",
            "report.json",
        ];
        let kept = ["misses_final.png", "detections_.png", "notes_00.png"];
        for name in names.iter().chain(&kept) {
            fs::write(out.join(name), b"x").unwrap();
        }
        remove_old(&out).unwrap();
        let mut left: Vec<String> = fs::read_dir(&out)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        fs::remove_dir_all(&out).unwrap();
        assert_eq!(left, ["detections_.png", "misses_final.png", "notes_00.png", "report.json"]);
    }

    #[test]
    #[ignore = "tool: ffmpeg"]
    fn an_event_in_the_clips_last_frames_still_gets_its_tile() {
        // Regression (a 10 fps clip, an event 0.3 s before its last frame): the tile's frame lay past the clip's end, and the run ended without a report.
        let dir = std::env::temp_dir().join(format!("detect-eval-tile-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("short.mkv");
        clip::fixture::h264("color=c=red:size=256x144:rate=10:duration=1", &clip);
        let region = RegionSpec { x: 0.0, y: 0.0, w: 1.0, h: 1.0, grid_w: 8, grid_h: 6 };
        // The last frame starts at 0.9 s; 0.3 s later the clip is over.
        let tile = decode_tile(&clip, &region, 0.9);
        fs::remove_dir_all(&dir).unwrap();
        let tile = tile.unwrap();
        assert_eq!((tile.width(), tile.height()), (256, 144));
    }
}

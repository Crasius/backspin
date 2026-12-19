//! The profile's maintenance commands: cutting a text mask from a reference frame and rewriting
//! the manifest (rule `detect`, DT-08).
//!
//! `cut-mask` reduces one frame of a clip with the profile's classes, runs the banner rule's
//! layout steps on it as the action reads them (its own word gap), takes the first candidate whose word width and gap fit the action (with
//! `--row`, the fitting one whose band starts nearest to that row: a word that stands alone has
//! no name to single it out among the runs of a busy frame), and
//! writes the text-class cells of the word's columns and its signature rows as the
//! action's mask: exactly the cells the rule correlates live. The mask's source (clip, time,
//! resolution, cell box) goes into the manifest, whose hashes are then rewritten.
//!
//! `probe` shows what the banner rule sees in one frame: the cells of each class per row, every
//! layout candidate with its word width and gap, and the hit. It answers why a banner a person
//! can read gave no hit: no band, no word left of the name, a width or a gap out of range, or a
//! score below the action's.

use std::fs;
use std::path::Path;

use bsp_detect::banner::{BannerRule, Candidate, line_rows};
use bsp_detect::profile::format::{Evaluation, KindScore, MaskSource};
use bsp_detect::profile::{
    BannerSpec, MANIFEST_FILE, Manifest, PROFILE_FILE, Profile, ProfileFile, TextMask,
};
use bsp_detect::sha256::sha256_hex;
use bsp_model::detect::{ClassMasks, FrameView, PixelLayout, RegionSpec, reduce};

use crate::clip;

/// Cuts the mask of the action showing `word` from `clip` at `time_s` into the profile folder.
pub fn cut_mask(
    dir: &Path,
    profile: &Profile,
    word: &str,
    clip_path: &Path,
    (time_s, row): (f64, Option<u16>),
) -> Result<(), String> {
    let spec = banner(profile)?;
    let action =
        spec.actions.iter().find(|a| a.word == word).ok_or_else(|| format!("no action {word}"))?;
    let masks = reduce_frame(profile, clip_path, time_s)?;
    let mut found: Option<Candidate> = None;
    BannerRule::new(spec).candidates_as(&masks, action, |c| {
        let nearer = |best: Candidate| {
            row.is_some_and(|row| c.band_top.abs_diff(row) < best.band_top.abs_diff(row))
        };
        if c.fits(action) && found.is_none_or(nearer) {
            found = Some(c);
        }
    });
    let candidate = found.ok_or_else(|| format!("no {word} layout at {time_s} s"))?;
    let rows = line_rows(spec, candidate.band_top);
    let (left, top) = (candidate.word.left, rows.start);
    let mask = TextMask::new(candidate.word.width(), rows.end - rows.start, |x, y| {
        masks.get(candidate.word_class, left + x, top + y)
    });
    for y in 0..mask.height() {
        let line: String =
            (0..mask.width()).map(|x| if mask.get(x, y) { '#' } else { '.' }).collect();
        crate::say(&line);
    }
    let png = mask.to_png()?;
    let file = mask_file(dir, word)?;
    fs::write(dir.join(&file), &png).map_err(|e| format!("{file}: {e}"))?;
    crate::say(&format!(
        "{file}: {} x {} cells, {} bytes, {candidate:?}",
        mask.width(),
        mask.height(),
        png.len()
    ));
    let info = clip::probe(clip_path)?;
    let source = MaskSource {
        file: file.clone(),
        word: word.to_owned(),
        clip: clip_path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned(),
        // A public clip's page is written into the manifest by hand.
        source: None,
        time_s,
        resolution: [info.width, info.height],
        hud_scale: profile.made_for().hud_scale.clone(),
        cells: [left, top, candidate.word.right, rows.end - 1],
    };
    let mut manifest = profile.manifest().clone();
    manifest.masks.retain(|m| m.file != file);
    manifest.masks.push(source);
    manifest.masks.sort_by(|a, b| a.file.cmp(&b.file));
    write_manifest(dir, manifest)
}

/// Prints what the banner rule sees in the frame of `clip_path` at `time_s` (module doc).
pub fn probe(profile: &Profile, clip_path: &Path, time_s: f64) -> Result<(), String> {
    let spec = banner(profile)?;
    let masks = reduce_frame(profile, clip_path, time_s)?;
    for (class, colour) in (0_u8..).zip(profile.classes()) {
        let rows: Vec<String> =
            (0..masks.grid_h()).map(|y| masks.row_count(class, y).to_string()).collect();
        crate::say(&format!("{} cells per row: {}", colour.name, rows.join(" ")));
    }
    let mut rule = BannerRule::new(spec);
    rule.candidates(&masks, |c| {
        let beside = c.name.zip(c.gap()).map_or_else(
            || "alone".to_owned(),
            |(name, gap)| {
                format!("gap {gap}, name {} to {} ({} wide)", name.left, name.right, name.width())
            },
        );
        crate::say(&format!(
            "candidate: class {}, band {}, word {} to {} ({} wide), {beside}",
            c.name_class,
            c.band_top,
            c.word.left,
            c.word.right,
            c.word.width(),
        ));
    });
    rule.readings(&masks, |hit| {
        let word = spec.actions.get(usize::from(hit.action)).map_or("?", |a| a.word.as_str());
        let c = hit.layout;
        let name = c.name.map_or_else(
            || "alone".to_owned(),
            |name| format!("name {} to {} ({} wide)", name.left, name.right, name.width()),
        );
        crate::say(&format!(
            "reading: {word}, score {:.3}, class {}, band {}, word {} to {} ({} wide), {name}",
            hit.score,
            c.name_class,
            c.band_top,
            c.word.left,
            c.word.right,
            c.word.width(),
        ));
    });
    match rule.scan(&masks) {
        Some(hit) => {
            let word = spec.actions.get(usize::from(hit.action)).map_or("?", |a| a.word.as_str());
            crate::say(&format!(
                "hit: {word}, score {:.3}, band {}",
                hit.score, hit.layout.band_top
            ));
        }
        None => crate::say("no hit"),
    }
    Ok(())
}

/// The action's mask file name, from `profile.json` (the loaded profile keeps only the mask).
fn mask_file(dir: &Path, word: &str) -> Result<String, String> {
    let text = fs::read_to_string(dir.join(PROFILE_FILE)).map_err(|e| e.to_string())?;
    let file: ProfileFile = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    file.banner
        .iter()
        .flat_map(|banner| &banner.actions)
        .find(|a| a.word == word)
        .map(|a| a.mask.clone())
        .ok_or_else(|| format!("no action {word} in {PROFILE_FILE}"))
}

/// The profile's banner: the mask tools cut and probe its words.
fn banner(profile: &Profile) -> Result<&BannerSpec, String> {
    profile.banner().ok_or_else(|| "the profile has no banner of words".to_owned())
}

/// One frame at `time_s` reduced to the banner region's masks.
fn reduce_frame(profile: &Profile, clip_path: &Path, time_s: f64) -> Result<ClassMasks, String> {
    let region = banner(profile)?.region;
    let frame = clip::frame_at(clip_path, &region, time_s)?;
    let classes = u8::try_from(profile.classes().len()).map_err(|e| e.to_string())?;
    let mut masks = ClassMasks::new(region.grid_w, region.grid_h, classes);
    let view = FrameView {
        width: frame.width,
        height: frame.height,
        stride: usize::try_from(frame.width).map_err(|e| e.to_string())? * 3,
        layout: PixelLayout::Rgb8,
        data: &frame.rgb,
    };
    let whole = RegionSpec { x: 0.0, y: 0.0, w: 1.0, h: 1.0, ..region };
    reduce(view, &whole, profile.classes(), &mut masks);
    Ok(masks)
}

/// Rewrites the manifest's hashes from the folder's files, and its evaluation from a run's
/// `report.json` when given.
pub fn rewrite_manifest(dir: &Path, run: Option<&Path>) -> Result<(), String> {
    let text =
        fs::read_to_string(dir.join(MANIFEST_FILE)).map_err(|e| format!("{MANIFEST_FILE}: {e}"))?;
    let mut manifest: Manifest =
        serde_json::from_str(&text).map_err(|e| format!("{MANIFEST_FILE}: {e}"))?;
    if let Some(run) = run {
        manifest.evaluation = Some(evaluation(run)?);
    }
    write_manifest(dir, manifest)
}

fn write_manifest(dir: &Path, mut manifest: Manifest) -> Result<(), String> {
    manifest.files.clear();
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        if path.is_file() && name != MANIFEST_FILE {
            let bytes = fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
            manifest.files.insert(name, sha256_hex(&bytes));
        }
    }
    let mut json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    json.push('\n');
    fs::write(dir.join(MANIFEST_FILE), json).map_err(|e| format!("{MANIFEST_FILE}: {e}"))
}

/// The totals of a run's `report.json`.
fn evaluation(run: &Path) -> Result<Evaluation, String> {
    let text =
        fs::read_to_string(run.join("report.json")).map_err(|e| format!("report.json: {e}"))?;
    let report: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("report.json: {e}"))?;
    let number = |v: &serde_json::Value, key: &str| {
        v.get(key)
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0)
    };
    let kinds = report
        .get("totals")
        .and_then(serde_json::Value::as_array)
        .ok_or("report.json without totals")?
        .iter()
        .filter_map(|t| {
            let kind = serde_json::from_value(t.get("kind")?.clone()).ok()?;
            Some(KindScore {
                kind,
                labelled: number(t, "labelled"),
                detected: number(t, "detected"),
                matched: number(t, "matched"),
            })
        })
        .collect();
    let clips =
        report.get("clips").and_then(serde_json::Value::as_array).map_or(&[][..], Vec::as_slice);
    let seconds: f64 = clips
        .iter()
        .filter_map(|c| {
            let window = c.get("window_s")?.as_array()?;
            Some(window.get(1)?.as_f64()? - window.first()?.as_f64()?)
        })
        .sum();
    Ok(Evaluation {
        run: run.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned(),
        labels: format!(
            "{} clips, {seconds:.0} s in the label files' windows, labels of the run's label folder",
            clips.len()
        ),
        kinds,
    })
}

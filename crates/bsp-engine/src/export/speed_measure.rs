//! The export's speed against real time, a child of the export's tests for their pattern clip: it
//! makes its own 1440p clip with the export's encoder and exports it. Run it optimised when no
//! game runs: `cargo test --release -p bsp-engine --lib -- --ignored export_speed --nocapture`.

use bsp_draw::reel::{Film, Source, Stands};
use bsp_model::settings::{GpuChoice, Picture};
use bsp_model::time::QpcClock;

use super::*;

/// `BSP_EXPORT_BENCH=<codec>:<fps>:<seconds>:<rounds>:<mbps>`
/// picks the 1440p pattern clip and how often it is exported; `av1:144:10:1:50` by default.
/// `BSP_EXPORT_SOURCE=<file>` exports a pattern clip an earlier run kept instead of making one,
/// so the process's memory is the export's alone.
///
/// `BSP_EXPORT_PRESETS` names what is exported, separated by commas: `overlay` ("Save with
/// overlay", the default), `discord`, `youtube`, `compact` (the shipped presets by their id).
/// `BSP_EXPORT_FILM=<file>` lays that video over the clip, on three tenths of its sides.
/// `BSP_EXPORT_LAYERS=none` exports them without what add-ons draw and without that video. `BSP_EXPORT_PICTURE` (`1080p`, `720p`)
/// gives the presets another size, `BSP_EXPORT_CARD` (a part of its name) another card.
/// `BSP_EXPORT_KEEP=<folder>` keeps a copy of the pattern clip and every exported
/// file there.
#[test]
#[ignore = "measure: the export's speed; the GPU's hardware encoder and decoder, release mode"]
fn export_speed_against_real_time() {
    let asked = std::env::var("BSP_EXPORT_BENCH").unwrap_or_else(|_| "av1:144:10:1:50".to_owned());
    let mut parts = asked.split(':');
    let codec = match parts.next() {
        Some("hevc") => VideoCodec::Hevc,
        Some("h264") => VideoCodec::H264,
        _ => VideoCodec::Av1,
    };
    let mut number = |default: u32| parts.next().and_then(|n| n.parse().ok()).unwrap_or(default);
    let (fps, seconds, rounds, mbps) = (number(144), number(10), number(1), number(50));
    let presets = std::env::var("BSP_EXPORT_PRESETS").unwrap_or_else(|_| "overlay".to_owned());
    let keep = std::env::var_os("BSP_EXPORT_KEEP").map(PathBuf::from);
    let dir = TempDir::new("export-speed");
    let kept = std::env::var_os("BSP_EXPORT_SOURCE").map(PathBuf::from);
    let source = kept.clone().unwrap_or_else(|| dir.join("pattern.mp4"));
    if kept.is_none() {
        write_pattern_clip(&source, pattern_1440p(codec, fps, seconds, mbps));
    }
    let size = std::fs::metadata(&source).unwrap().len();
    let decoded = {
        let clip = Clip::open(&source, None).unwrap();
        eprintln!(
            "pattern clip: {:?} {} at {} fps, {:.1} s, {size} bytes",
            clip.spec.config.codec(),
            clip.size(),
            clip.spec.frame_rate.rounded(),
            clip.length().as_secs_f64()
        );
        u32::try_from(clip.last - clip.key + 1).unwrap()
    };
    if let (Some(keep), None) = (&keep, &kept) {
        // For a run of the worker process on the same clip.
        std::fs::copy(&source, keep.join("pattern.mp4")).unwrap();
    }
    let is_plain = std::env::var("BSP_EXPORT_LAYERS").is_ok_and(|layers| layers == "none");
    let picture = std::env::var("BSP_EXPORT_PICTURE").ok().map(|name| match name.as_str() {
        "1080p" => Picture::P1080,
        "720p" => Picture::P720,
        _ => Picture::Source,
    });
    let card = std::env::var("BSP_EXPORT_CARD").ok().map(|part| {
        let cards = bsp_gpu::list_adapters().unwrap();
        let card = cards.into_iter().find(|card| card.name.contains(&part)).unwrap();
        GpuChoice { name: Some(card.name), luid: card.luid }
    });
    let layers = |dir: &TempDir| layers_and(dir, asked_film());
    let shipped = ExportPreset::shipped();
    for name in presets.split(',') {
        let preset = shipped.iter().find(|preset| preset.id.as_str() == name);
        for round in 0..rounds {
            let destination = dir.join(&format!("out-{name}-{round}.mp4"));
            let job = match preset {
                Some(preset) => {
                    preset_job(&source, destination.clone(), preset, preset.codec, layers(&dir))
                }
                None => overlay_job(&source, destination.clone(), layers(&dir)),
            };
            let mut job = Job { adapter: card.clone(), ..job };
            if is_plain {
                job.layers = None;
            }
            if let (Video::Preset { picture: own, .. }, Some(picture)) = (&mut job.video, picture) {
                *own = picture;
            }
            let mut peak = (0u64, 0u64);
            let report = run(&job, &QpcClock, &Control::new(), &mut |_| {
                let (private, working) = crate::clips::platform::probes::process_memory();
                peak = (peak.0.max(private), peak.1.max(working));
            })
            .unwrap();
            print_speed(&format!("{name} {round}"), &job, &report, (decoded, peak));
            if let Some(keep) = &keep {
                std::fs::copy(&destination, keep.join(format!("out-{name}.mp4"))).unwrap();
            }
            std::fs::remove_file(&destination).unwrap();
        }
    }
}

/// The film of `BSP_EXPORT_FILM`, over both layers.
fn asked_film() -> Vec<Film> {
    let film = |file| Film {
        over: 2,
        title: "film".to_owned(),
        file: PathBuf::from(file),
        source: Source::Video { start: 0 },
        shown: None,
        stands: Stands { middle: [0.8, 0.8], size: [96.0, 54.0] },
        round: 3.0,
    };
    std::env::var_os("BSP_EXPORT_FILM").map(film).into_iter().collect()
}

/// One line of [`export_speed_against_real_time`]: `decoded` is the clip's frames, `peak` the
/// process's largest private bytes and working set as the progress saw them.
fn print_speed(name: &str, job: &Job, report: &Report, (decoded, peak): (u32, (u64, u64))) {
    let Timings { open, decode, paint, encode, mix, write } = report.timings;
    let passes = f64::from(report.passes);
    #[expect(clippy::cast_precision_loss, reason = "a frame count")]
    let per_encoded = |span: TimeSpan| span.as_secs_f64() * 1e3 / (report.frames as f64 * passes);
    let per_decoded = decode.as_secs_f64() * 1e3 / (f64::from(decoded) * passes);
    let Plan { size, frame_rate, video_bitrate, .. } = report.plan;
    let limit = match job.video {
        Video::Preset { limit: Limit::Size(limit), .. } => limit.as_bytes(),
        _ => 0,
    };
    // What stands beside the video in the file, and so the first pass's size as the fit loop
    // reckoned it (a little above the file it would have been: the container's bound).
    let last = report.pass_bytes[usize::from(report.passes) - 1];
    let first = report.pass_bytes[0] + (report.bytes.as_bytes() - last);
    eprintln!(
        "export {name}: {size} at {} fps and {video_bitrate}; {} frames of {:.2} s in {:.2} s, \
         {:.2}x real time; open {:.2} s; decode {per_decoded:.2} ms per decoded frame; per encoded frame: \
         paint {:.2} ms, encode {:.2} ms; mix {:.2} s; write {:.2} s; {} \
         rasters; {} bytes in {} pass(es), the first pass {first} bytes of a limit of {limit}; \
         peak {} MB private, {} MB working set",
        frame_rate.rounded(),
        report.frames,
        report.duration.as_secs_f64(),
        report.elapsed.as_secs_f64(),
        report.duration.as_secs_f64() / report.elapsed.as_secs_f64(),
        open.as_secs_f64(),
        per_encoded(paint),
        per_encoded(encode),
        mix.as_secs_f64(),
        write.as_secs_f64(),
        report.rasters,
        report.bytes.as_bytes(),
        report.passes,
        peak.0 / 1_000_000,
        peak.1 / 1_000_000,
    );
}

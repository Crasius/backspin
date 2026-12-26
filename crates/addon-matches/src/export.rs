//! Copies of a clip for another place, made by the recorder's own export worker as the app's
//! presets are.

use std::io::{self, BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use bsp_ipc::{EXPORT_ARG, ExportFailure, ExportJob, ExportNotice, SoundAsk, VideoAsk};
use bsp_model::time::TimeSpan;
use bsp_model::units::Bitrate;

/// `CREATE_NO_WINDOW`.
const NO_WINDOW: u32 = 0x0800_0000;

/// Makes a copy of `video` at `copy` with the picture `ask` and one mixed sound track, for `place`
/// ("Discord"); why not, in the user's words. `progress` hears the frames done and their number;
/// the work stops once `is_wanted` says no.
pub fn copy(
    paths: (&Path, &Path),
    ask: VideoAsk,
    place: &str,
    progress: &mut dyn FnMut(u64, u64),
    is_wanted: &dyn Fn() -> bool,
) -> Result<(), String> {
    let recorder = recorder().ok_or("Backspin's recorder was not found.")?;
    copy_with(&recorder, paths, ask, place, progress, is_wanted)
}

fn copy_with(
    recorder: &Path,
    (video, copy): (&Path, &Path),
    ask: VideoAsk,
    place: &str,
    progress: &mut dyn FnMut(u64, u64),
    is_wanted: &dyn Fn() -> bool,
) -> Result<(), String> {
    let job = ExportJob {
        source: video.to_owned(),
        destination: copy.to_owned(),
        range: None,
        video: ask,
        sound: SoundAsk::Mix { bitrate: Bitrate::from_kbps(128), gains: Vec::new() },
        overlay: None,
        cover: None,
    };
    let folder = copy.parent().unwrap_or(Path::new("."));
    make_with(recorder, &job, folder, place, progress, is_wanted).map(drop)
}

/// Runs `job` to its end, with its file in `folder`; the new file's length. `place` as in [`copy`].
pub fn make(
    job: &ExportJob,
    folder: &Path,
    place: &str,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<TimeSpan, String> {
    let recorder = recorder().ok_or("Backspin's recorder was not found.")?;
    make_with(&recorder, job, folder, place, progress, &|| true)
}

fn make_with(
    recorder: &Path,
    job: &ExportJob,
    folder: &Path,
    place: &str,
    progress: &mut dyn FnMut(u64, u64),
    is_wanted: &dyn Fn() -> bool,
) -> Result<TimeSpan, String> {
    remove(&job.destination);
    let name = job.destination.with_extension("job.json");
    let file = folder.join(name.file_name().unwrap_or_default());
    let written = job.to_json().map_err(io::Error::from);
    written
        .and_then(|text| std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&file, text)))
        .map_err(|error| format!("The job was not written: {error}."))?;
    let ended = work(recorder, &file, place, progress, is_wanted);
    remove(&file);
    ended
}

/// Runs the worker `recorder` on the job in `file` to its end.
fn work(
    recorder: &Path,
    file: &Path,
    place: &str,
    progress: &mut dyn FnMut(u64, u64),
    is_wanted: &dyn Fn() -> bool,
) -> Result<TimeSpan, String> {
    let mut command = Command::new(recorder);
    command.arg(EXPORT_ARG).arg(file).creation_flags(NO_WINDOW);
    // Its input stays open while it works: the end of it means cancel.
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut worker = command.spawn().map_err(|error| format!("The export: {error}."))?;
    let mut ended = Err("The copy ended without a result.".to_owned());
    let output = worker.stdout.take().map(BufReader::new);
    for line in output.into_iter().flat_map(BufRead::lines).map_while(Result::ok) {
        if !is_wanted() {
            drop(worker.stdin.take());
        }
        match ExportNotice::from_line(&line) {
            Some(ExportNotice::Progress { frames_done, frames, .. }) => {
                progress(frames_done, frames);
            }
            Some(ExportNotice::Done { duration, .. }) => ended = Ok(duration),
            Some(ExportNotice::Failed { reason, detail }) => {
                tracing::warn!(?reason, "The copy failed: {detail}");
                ended = Err(match reason {
                    ExportFailure::TooLong => {
                        format!("The clip is too long for {place}. Shorten it in Trim.")
                    }
                    ExportFailure::NoEncoder => {
                        "No hardware encoder is free. Close other programs that record.".to_owned()
                    }
                    _ => format!("A copy for {place} could not be made."),
                });
            }
            Some(ExportNotice::Started { .. }) | None => {}
        }
    }
    worker.wait().map_err(|error| format!("The export: {error}."))?;
    ended
}

/// The recorder's program: two folders above the add-on's (`addons\matches\`).
fn recorder() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(recorder) = std::env::var_os("BSP_RECORDER") {
        return Some(recorder.into());
    }
    let own = std::env::current_exe().ok()?;
    let base = own.ancestors().nth(3)?;
    Some(base.join(bsp_model::exe::RECORDER)).filter(|exe| exe.is_file())
}

pub fn remove(file: &Path) {
    if let Err(error) = std::fs::remove_file(file)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("{} stays behind: {error}", file.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{discord, phone};

    /// Run by hand with a recorder's program and a clip: it needs a graphics card's encoder.
    #[test]
    #[ignore = "needs BSP_RECORDER, BSP_CLIP and a hardware encoder"]
    fn a_large_clip_is_made_small_enough() {
        let path = |name| PathBuf::from(std::env::var_os(name).unwrap());
        let folder = std::env::temp_dir().join(format!("bsp-export-{}", std::process::id()));
        let clip = path("BSP_CLIP");
        let size = |file: &Path| file.metadata().unwrap().len();
        for (ask, name) in [(discord::SMALLER, "discord.mp4"), (phone::FITTED, "phone.mp4")] {
            let copy = folder.join(name);
            let made = copy_with(
                &path("BSP_RECORDER"),
                (&clip, &copy),
                ask,
                "a test",
                &mut |_, _| {},
                &|| true,
            );
            made.unwrap();
            println!("{name}: {} to {} bytes", size(&clip), size(&copy));
            assert!(size(&copy) < size(&clip));
            assert!(name != "discord.mp4" || size(&copy) <= 10 * 1024 * 1024);
        }
        let stopped = folder.join("stopped.mp4");
        let ended = copy_with(
            &path("BSP_RECORDER"),
            (&clip, &stopped),
            phone::FITTED,
            "a test",
            &mut |_, _| {},
            &|| false,
        );
        assert!(ended.is_err() && !stopped.exists(), "a closed sheet ends the work");
        std::fs::remove_dir_all(folder).unwrap();
    }
}

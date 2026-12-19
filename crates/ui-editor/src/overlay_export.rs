//! "Export with overlay" as the editor sees it: the third save, the only one that re-encodes. The
//! whole clip is written again with the overlay's parts burnt into its picture.
//!
//! - **The plan** (`crate::logic::export::OverlayExportPlan`) is decided before anything runs: the new
//!   clip's sidecar and name, and the overlay as the clip shows it now.
//! - **The work is the app's** ([`Exporter`]): the editor links no decoder loop and no encoder.
//!   The app starts the recorder's binary as a worker and follows it; here it is a function that
//!   takes the job ([`OverlayExport`]) and the watch and returns when the export has ended.
//! - **The watch** ([`ExportWatch`]) is what the page and the export share while it runs: how far
//!   it is, each step waking the page, and the user's Cancel, which reaches the export at once
//!   through the way the exporter registered ([`ExportWatch::on_cancel`]).
//! - **A failure has a kind** ([`ExportFailure`]) with the user's sentence (UW-03).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::clip::InputOverlay;
use bsp_model::time::TimeSpan;

/// One export, as the app's exporter is asked for it.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayExport {
    /// The clip's video; its input track lies beside it.
    pub source: PathBuf,
    /// The new file: a free name in the clip's folder.
    pub destination: PathBuf,
    pub overlay: InputOverlay,
}

/// What a finished export reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportDone {
    /// The new clip's presented length.
    pub duration: TimeSpan,
}

/// Why an export did not finish (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFailure {
    /// The user's Cancel.
    Cancelled,
    FullChroma,
    TenBit,
    NoDecoder,
    NoInput,
    NothingToDraw,
    NoEncoder,
    DiskFull,
    /// The clip could not be read.
    Source,
    /// The recorder's program, which does the export, is not beside the app or did not start.
    NoWorker,
    /// Every name for the new clip is taken in its folder.
    NoName,
    /// The new video is written, its sidecar is not.
    Details,
    /// A shot start writes nothing next to a clip.
    Refused,
    Other,
}

impl ExportFailure {
    /// The user's sentence: what happened and, where there is one, the way out (UW-03).
    pub const fn sentence(self) -> &'static str {
        match self {
            Self::Cancelled => "The export was cancelled.",
            Self::FullChroma => "A 4:4:4 clip cannot be exported with its overlay.",
            Self::TenBit => "A 10-bit clip cannot be exported with its overlay.",
            Self::NoDecoder => "This PC has no decoder for the clip's video.",
            Self::NoInput => "The clip's input data could not be read.",
            Self::NothingToDraw => {
                "The overlay shows nothing on this clip. Switch Mouse or Keys on and try again."
            }
            Self::NoEncoder => {
                "The NVIDIA encoder is not available. Another program may be using it, or the \
                 graphics driver is too old."
            }
            Self::DiskFull => "The drive is full. Free some space and try again.",
            Self::Source => {
                "The clip could not be read. It may be damaged or gone from its folder."
            }
            Self::NoWorker => {
                "Backspin Recorder.exe does the export and did not start. It belongs beside \
                 Backspin.exe."
            }
            Self::NoName => {
                "Every name for the new clip is taken in its folder. Rename or move some clips \
                 and try again."
            }
            Self::Details => {
                "The new clip was written, but its details were not. Check the drive and try again."
            }
            Self::Refused => "A shot start changes no clip.",
            Self::Other => "The export stopped with an error. Try again.",
        }
    }
}

/// The app's export of one clip: it returns when the export has ended, tells `watch` how far it
/// is and ends early when the watch is cancelled (module doc).
pub type Exporter =
    Arc<dyn Fn(&OverlayExport, &ExportWatch) -> Result<ExportDone, ExportFailure> + Send + Sync>;

/// What reaches a running export when the user cancels it.
type Stop = Box<dyn FnOnce() + Send>;

/// What the page and a running export share (module doc).
pub struct ExportWatch {
    frames_done: AtomicU64,
    frames: AtomicU64,
    is_cancelled: AtomicBool,
    /// Wakes the page: a step of the progress shows without the page asking for it.
    wake: Box<dyn Fn() + Send + Sync>,
    stop: Mutex<Option<Stop>>,
}

impl ExportWatch {
    /// A watch of an export that has not told anything yet; `wake` repaints the page.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            frames_done: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            is_cancelled: AtomicBool::new(false),
            wake: Box::new(wake),
            stop: Mutex::new(None),
        }
    }

    /// The export is `frames_done` of `frames` far.
    pub fn tell(&self, frames_done: u64, frames: u64) {
        self.frames_done.store(frames_done, Ordering::Relaxed);
        self.frames.store(frames, Ordering::Relaxed);
        (self.wake)();
    }

    /// How far the export is, 0 to 1; `None` before its first frame.
    pub fn fraction(&self) -> Option<f32> {
        let frames = self.frames.load(Ordering::Relaxed);
        let done = self.frames_done.load(Ordering::Relaxed).min(frames);
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "a share of a frame count, shown as a bar and a whole percent"
        )]
        let fraction = (done as f64 / frames.max(1) as f64) as f32;
        (frames > 0).then_some(fraction)
    }

    /// The user's Cancel: the export hears it at once.
    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
        let stop = self.stop.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(stop) = stop {
            stop();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Relaxed)
    }

    /// The exporter's way to end its export, run once when the user cancels: at once when they
    /// already did.
    pub fn on_cancel(&self, stop: impl FnOnce() + Send + 'static) {
        let mut slot = self.stop.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_cancelled() {
            drop(slot);
            stop();
        } else {
            *slot = Some(Box::new(stop));
        }
    }

    /// Lets go of the exporter's way to end the export, once it has ended.
    pub fn ended(&self) {
        self.stop.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    #[test]
    fn the_watch_tells_how_far_the_export_is_and_wakes_the_page() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = Arc::clone(&wakes);
        let watch = ExportWatch::new(move || {
            woken.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(watch.fraction(), None, "nothing told yet");
        watch.tell(30, 120);
        assert_eq!(watch.fraction(), Some(0.25));
        watch.tell(200, 120);
        assert_eq!(watch.fraction(), Some(1.0), "never past the end");
        assert_eq!(wakes.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_cancel_reaches_the_export_once_whenever_its_way_was_registered() {
        let stops = Arc::new(AtomicUsize::new(0));
        let stop = |stops: &Arc<AtomicUsize>| {
            let stops = Arc::clone(stops);
            move || {
                stops.fetch_add(1, Ordering::Relaxed);
            }
        };
        let watch = ExportWatch::new(|| {});
        watch.on_cancel(stop(&stops));
        assert!(!watch.is_cancelled());
        watch.cancel();
        watch.cancel();
        assert!(watch.is_cancelled());
        assert_eq!(stops.load(Ordering::Relaxed), 1, "once");
        // Cancelled before the export registered its way: it runs at registration.
        let early = ExportWatch::new(|| {});
        early.cancel();
        early.on_cancel(stop(&stops));
        assert_eq!(stops.load(Ordering::Relaxed), 2);
        // An export that ended takes its way back.
        let ended = ExportWatch::new(|| {});
        ended.on_cancel(stop(&stops));
        ended.ended();
        ended.cancel();
        assert_eq!(stops.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn every_failure_has_a_sentence() {
        let all = [
            ExportFailure::Cancelled,
            ExportFailure::FullChroma,
            ExportFailure::TenBit,
            ExportFailure::NoDecoder,
            ExportFailure::NoInput,
            ExportFailure::NothingToDraw,
            ExportFailure::NoEncoder,
            ExportFailure::DiskFull,
            ExportFailure::Source,
            ExportFailure::NoWorker,
            ExportFailure::NoName,
            ExportFailure::Details,
            ExportFailure::Refused,
            ExportFailure::Other,
        ];
        for failure in all {
            let sentence = failure.sentence();
            assert!(sentence.ends_with('.') && sentence.len() > 20, "{failure:?}: {sentence}");
        }
    }
}

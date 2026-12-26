//! An upload's life in the library's words (that it worked, how far it is, and no lasting label
//! once it is done): what the app's add-ons report about a clip ([`Live`]) and the few words a card
//! and the viewer say about it.
//!
//! Every add-on's upload reads the same: **queued** at once when the user picks the upload,
//! **going** with how far it is, its rate and the time left, **waiting** with its reason on the
//! card itself ("Waits: game running", the add-on's badge, never a bare "waiting") and in the
//! sentence what ends the wait, **failed** with why and a way to try again, and **done**: a short
//! "Uploaded" ([`MOMENT_HOLD`], then a fade) after which only the quiet mark of the clip's place
//! stays. The card carries the short form ([`pill`]); the tooltip, the screen reader and the
//! viewer's header carry the sentence ([`sentence`]).

use bsp_i18n::{Value, t};
use std::path::PathBuf;
use ui_theme::theme::icons;

/// Where an upload stands (`bsp_addon::message::slot::Phase` in the library's words).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Upload {
    Queued,
    Going,
    Waiting,
    Failed,
    Done,
}

/// What an add-on reports about a clip now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    /// The add-on that said it: "Try again" asks it again.
    pub addon: String,
    /// The clip's upload, while it has one; `None` for a job of the app's (a download) or a
    /// plain line of the add-on's.
    pub upload: Option<Upload>,
    /// The add-on's words: where it goes, why it waits or failed, or its plain line.
    pub words: Option<String>,
    /// The add-on's short words for the card while the upload is queued or waits ("Waits: game
    /// running"); `None` keeps the phase's own word.
    pub badge: Option<String>,
    /// How far it is: `done` of `total`, in the unit the add-on counts in (bytes for an upload).
    pub progress: Option<(u64, u64)>,
    /// Bytes a second while it goes.
    pub rate: Option<u64>,
    /// The add-on's line has a warning or bad tone.
    pub is_warning: bool,
    /// When the app saw it go up, in the frame clock's seconds (`egui::InputState::time`), while
    /// the "Uploaded" moment may still show.
    pub done_at: Option<f64>,
    /// A picture on this PC and a few words, for a card that shows nothing else.
    pub portrait: Option<(PathBuf, String)>,
    /// The pill's icon, where the phase's own does not say what runs (a job of the app's).
    pub icon: Option<icons::Icon>,
    /// The step of a job in several, from 1, and how many there are: `progress` counts that step
    /// alone, and the bar has a piece for each, a short one for the last, which finishes the job.
    pub step: Option<(u8, u8)>,
}

/// The "Uploaded" moment stands this long before it fades (our own: long enough to be seen after a
/// glance away, short enough not to become a lasting label).
pub const MOMENT_HOLD: f64 = 2.4;

impl Live {
    /// The part done, 0 to 1, while the add-on says how far it is.
    pub fn fraction(&self) -> Option<f32> {
        let (done, total) = self.progress?;
        if total == 0 {
            return None;
        }
        #[expect(clippy::cast_precision_loss, reason = "a bar's length, not a byte count")]
        let part = done.min(total) as f32 / total as f32;
        Some(part)
    }

    /// Whether the "Uploaded" moment still stands at `now` (the frame clock's seconds).
    pub fn is_moment(&self, now: f64) -> bool {
        self.upload == Some(Upload::Done)
            && self.done_at.is_some_and(|at| (0.0..MOMENT_HOLD).contains(&(now - at)))
    }

    /// Seconds until the moment ends, while it stands.
    pub fn moment_left(&self, now: f64) -> Option<f64> {
        let at = self.done_at.filter(|_| self.is_moment(now))?;
        Some(MOMENT_HOLD - (now - at))
    }
}

/// The card's short words for `live` at `now`: what its pill says. `None` where the card stays
/// quiet (a plain line in a calm tone, a done upload after its moment).
pub fn pill(live: &Live, now: f64) -> Option<String> {
    match live.upload {
        Some(Upload::Queued) => {
            Some(live.badge.clone().unwrap_or_else(|| t!("upload.queued").to_owned()))
        }
        Some(Upload::Going) => {
            Some(live.fraction().map_or_else(|| t!("upload.going").to_owned(), percent))
        }
        Some(Upload::Waiting) => {
            Some(live.badge.clone().unwrap_or_else(|| t!("upload.waiting").to_owned()))
        }
        Some(Upload::Failed) => Some(t!("upload.failed").to_owned()),
        Some(Upload::Done) => live.is_moment(now).then(|| t!("upload.done").to_owned()),
        None if live.is_warning => live.words.clone(),
        None => None,
    }
}

/// The sentence for `live`: the tooltip, the screen reader and the viewer's header.
/// "Uploading to Backblaze B2: 42 %, 3.1 MB/s, about 2 min left".
pub fn sentence(live: &Live) -> Option<String> {
    let words = live.words.as_deref();
    Some(match live.upload {
        Some(Upload::Queued) => words.unwrap_or(t!("upload.queued_for")).to_owned(),
        Some(Upload::Going) => {
            let mut said = words.unwrap_or(t!("upload.going")).to_owned();
            let mut parts = Vec::new();
            parts.extend(live.fraction().map(percent));
            parts.extend(live.rate.filter(|rate| *rate > 0).map(rate));
            parts.extend(left(live));
            if !parts.is_empty() {
                said.push_str(": ");
                said.push_str(&parts.join(", "));
            }
            said
        }
        Some(Upload::Waiting) => match words {
            Some(why) => t!("upload.waits_why", why),
            None => t!("upload.waits").to_owned(),
        },
        Some(Upload::Failed) => match words {
            Some(why) => t!("upload.failed_why", why),
            None => t!("upload.failed_plain").to_owned(),
        },
        Some(Upload::Done) => words.unwrap_or(t!("upload.done")).to_owned(),
        None => return live.words.clone(),
    })
}

/// What stands on a clip's card or in the viewer's header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// The quiet cloud of a clip with a copy elsewhere; its words are only the sentence.
    Quiet,
    /// A pill: the upload's phase (`None` for an add-on's line in a warning tone) and its
    /// short words ([`pill`]).
    Pill { upload: Option<Upload>, words: String },
}

/// What a clip shows at `now` with what `live` reports and the words of its place (`place`,
/// "Also on Backblaze B2"; `None` for a clip only on this PC): the card's or the header's
/// form, and the sentence. The upload's pill comes first; without one a clip with a copy shows
/// the quiet cloud, whose sentence is its place joined by an add-on's calm line.
pub fn shown(
    live: Option<&Live>,
    place: Option<String>,
    now: f64,
) -> (Option<Shown>, Option<String>) {
    if let Some(live) = live
        && let Some(words) = pill(live, now)
    {
        return (Some(Shown::Pill { upload: live.upload, words }), sentence(live));
    }
    // A done upload's own words leave with its moment; another calm line joins the place's.
    let calm = live.filter(|live| live.upload != Some(Upload::Done)).and_then(sentence);
    match place {
        Some(place) => {
            let said = [Some(place), calm].into_iter().flatten().collect::<Vec<_>>().join(". ");
            (Some(Shown::Quiet), Some(said))
        }
        None => (None, calm),
    }
}

/// "42 %": whole percent, never 100 before the end.
pub fn percent(part: f32) -> String {
    let whole = (part.clamp(0.0, 1.0) * 100.0).floor();
    format!("{whole} %")
}

/// "3.1 MB/s", "850 KB/s": decimal units, as a line's speed is sold.
pub fn rate(bytes_per_second: u64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "a rate for the user's eyes")]
    let rate = bytes_per_second as f64;
    if rate >= 1e9 {
        t!("upload.rate.gb", rate = Value::decimal(rate / 1e9, 1))
    } else if rate >= 1e6 {
        t!("upload.rate.mb", rate = Value::decimal(rate / 1e6, 1))
    } else {
        t!("upload.rate.kb", rate = Value::decimal((rate / 1e3).max(1.0), 0))
    }
}

/// The time left at the rate measured: "about 2 min left", "under a minute left".
pub fn left(live: &Live) -> Option<String> {
    let (done, total) = live.progress?;
    let rate = live.rate.filter(|rate| *rate > 0)?;
    let seconds = total.saturating_sub(done).div_ceil(rate);
    Some(match seconds {
        0..60 => t!("upload.left.under_a_minute").to_owned(),
        60..5_400 => t!("upload.left.minutes", count = seconds.div_ceil(60)),
        _ => t!("upload.left.hours", count = seconds.div_ceil(3_600)),
    })
}

#[cfg(test)]
mod tests {
    use super::{Live, MOMENT_HOLD, Upload, pill, rate, sentence};

    fn going(done: u64, total: u64, per_second: Option<u64>) -> Live {
        Live {
            addon: "cloud-s3".to_owned(),
            upload: Some(Upload::Going),
            words: Some("Uploading to Backblaze B2".to_owned()),
            progress: Some((done, total)),
            rate: per_second,
            ..Live::default()
        }
    }

    /// Each phase reads in a word or two on the card and a sentence elsewhere; the percent
    /// never says 100 before the end and the time left follows the rate.
    #[test]
    fn each_phase_has_its_short_words_and_its_sentence() {
        let half = going(50, 100, None);
        assert_eq!(pill(&half, 0.0).as_deref(), Some("50 %"));
        assert_eq!(pill(&going(999, 1_000, None), 0.0).as_deref(), Some("99 %"));
        let fast = going(42_000_000, 400_000_000, Some(3_100_000));
        assert_eq!(
            sentence(&fast).as_deref(),
            Some("Uploading to Backblaze B2: 10 %, 3.1 MB/s, about 2 min left")
        );
        assert_eq!(sentence(&going(0, 0, None)).as_deref(), Some("Uploading to Backblaze B2"));
        let queued = Live { upload: Some(Upload::Queued), ..Live::default() };
        assert_eq!(pill(&queued, 0.0).as_deref(), Some("Queued"));
        let game = Some("A game is running. It starts a minute after the game ends.".to_owned());
        let badge = Some("Waits: game running".to_owned());
        let waiting = Live { upload: Some(Upload::Waiting), words: game, badge, ..Live::default() };
        assert_eq!(pill(&waiting, 0.0).as_deref(), Some("Waits: game running"), "the reason");
        assert_eq!(
            sentence(&waiting).as_deref(),
            Some("Waiting to upload. A game is running. It starts a minute after the game ends.")
        );
        let older = Live { upload: Some(Upload::Waiting), ..Live::default() };
        assert_eq!(pill(&older, 0.0).as_deref(), Some("Waiting"), "an add-on without a badge");
        let behind = Some("Waits: another upload".to_owned());
        let queued = Live { upload: Some(Upload::Queued), badge: behind, ..Live::default() };
        assert_eq!(pill(&queued, 0.0).as_deref(), Some("Waits: another upload"));
        let refused = Some("The bucket refused the file.".to_owned());
        let failed = Live { upload: Some(Upload::Failed), words: refused, ..Live::default() };
        assert_eq!(pill(&failed, 0.0).as_deref(), Some("Upload failed"));
        assert_eq!(
            sentence(&failed).as_deref(),
            Some("Upload failed. The bucket refused the file.")
        );
        assert_eq!(rate(850_000), "850 KB/s");
        assert_eq!(rate(12), "1 KB/s");
    }

    /// "Uploaded" stands for its moment and then the card is quiet; a calm plain line never
    /// takes the card, a warning one does.
    #[test]
    fn the_uploaded_moment_passes_and_a_calm_line_stays_off_the_card() {
        let done = Live { upload: Some(Upload::Done), done_at: Some(10.0), ..Live::default() };
        assert_eq!(pill(&done, 10.5).as_deref(), Some("Uploaded"));
        assert!(done.moment_left(10.5).is_some_and(|left| (left - 1.9).abs() < 1e-9));
        assert_eq!(pill(&done, 10.0 + MOMENT_HOLD), None, "the moment passed");
        let seen = Live { upload: Some(Upload::Done), ..Live::default() };
        assert_eq!(pill(&seen, 0.0), None, "done before the app looked: no moment");
        let calm = Live { words: Some("On the NAS · Verified".to_owned()), ..Live::default() };
        assert_eq!(pill(&calm, 0.0), None);
        assert_eq!(sentence(&calm).as_deref(), Some("On the NAS · Verified"));
        let gone = Live { is_warning: true, ..calm };
        assert_eq!(pill(&gone, 0.0).as_deref(), Some("On the NAS · Verified"));
    }
}

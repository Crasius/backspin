//! The activity log (UW-02): what happened in the background while the user did something else.
//! Only the user's own actions toast; a failed save, a recorder that is not running, a health issue
//! or a damaged settings file land here, newest first.
//!
//! The log holds at most [`ACTIVITY_BOUND`] entries (our own number: enough for a long session,
//! small enough to draw and copy at once). The oldest entry goes first, and the copied text says
//! how many went. One about files has their folder with it, which the dialog opens. Each entry keeps
//! its time and its words as text, so drawing it formats nothing;
//! a switch of the language says the words again ([`ActivityLog::say_again`]), but for those that
//! came finished.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use bsp_i18n::{Kept, kept, t};
use bsp_model::time::{Clock, WallTime};
use bsp_store::AppPaths;
use bsp_store::json_file::LoadNote;

/// The most entries the log keeps.
pub const ACTIVITY_BOUND: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

impl Level {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Info => t!("activity.info"),
            Self::Warning => t!("activity.warning"),
            Self::Error => t!("activity.error"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub level: Level,
    pub at: WallTime,
    /// The local time of day, "14:03:12".
    pub time: String,
    pub text: String,
    /// The folder of the files it is about.
    pub folder: Option<PathBuf>,
    /// What `text` says, for another language.
    said: Kept,
}

pub struct ActivityLog {
    entries: VecDeque<Entry>,
    dropped: u64,
    clock: Arc<dyn Clock>,
    offset_minutes: i32,
}

impl ActivityLog {
    pub fn new(clock: Arc<dyn Clock>, offset_minutes: i32) -> Self {
        Self { entries: VecDeque::new(), dropped: 0, clock, offset_minutes }
    }

    pub fn push(&mut self, level: Level, said: impl Into<Kept>) {
        self.push_about(level, said, None);
    }

    /// [`Self::push`] about the files in `folder`.
    pub fn push_about(&mut self, level: Level, said: impl Into<Kept>, folder: Option<PathBuf>) {
        if self.entries.len() >= ACTIVITY_BOUND {
            self.entries.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        let at = self.clock.wall_now();
        let civil = at.with_offset_minutes(self.offset_minutes).to_civil();
        let time = format!("{:02}:{:02}:{:02}", civil.hour, civil.minute, civil.second);
        let said = said.into();
        self.entries.push_back(Entry { level, at, time, text: said.said(), folder, said });
    }

    /// Says every entry in the language in use.
    pub(crate) fn say_again(&mut self) {
        for entry in &mut self.entries {
            entry.text = entry.said.said();
        }
    }

    pub fn newest_first(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().rev()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Entries that left the log because it was full.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// The whole log as text, newest first, one entry per line with its date.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        if self.dropped > 0 {
            let _infallible = writeln!(text, "{}", t!("activity.dropped", count = self.dropped));
        }
        for entry in self.newest_first() {
            let civil = entry.at.with_offset_minutes(self.offset_minutes).to_civil();
            let _infallible = writeln!(
                text,
                "{:04}-{:02}-{:02} {} {}: {}",
                civil.year,
                civil.month,
                civil.day,
                entry.time,
                entry.level.word(),
                entry.text
            );
        }
        text
    }
}

/// A new page's activity log, which names a settings file that did not load as it is.
pub(crate) fn opened(
    clock: Arc<dyn Clock>,
    utc_offset_minutes: i32,
    note: Option<&LoadNote>,
    paths: &AppPaths,
) -> ActivityLog {
    let mut activity = ActivityLog::new(clock, utc_offset_minutes);
    if let Some(note) = note {
        activity.push(Level::Warning, load_note(note, paths));
    }
    activity
}

/// Why the settings are not exactly the file's content, for the activity log.
pub(crate) fn load_note(note: &LoadNote, paths: &AppPaths) -> Kept {
    let file = paths.settings_file().display().to_string();
    match note {
        LoadNote::Unreadable { .. } => kept!("settings_file.unreadable", file),
        LoadNote::Corrupt { backup: Some(backup), .. } => {
            kept!("settings_file.moved", backup = backup.display().to_string())
        }
        LoadNote::Corrupt { backup: None, .. } => kept!("settings_file.damaged", file),
        LoadNote::Repaired { backup, sections } => {
            let parts = sections.join(", ");
            match backup {
                Some(backup) => kept!(
                    "settings_file.repaired_kept",
                    parts,
                    backup = backup.display().to_string()
                ),
                None => kept!("settings_file.repaired", parts),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::{ManualClock, TimeSpan, Timestamp};

    use super::*;

    fn log() -> (ActivityLog, ManualClock) {
        // 2026-11-07 13:00:00 UTC.
        let clock =
            ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(1_794_056_400_000));
        (ActivityLog::new(Arc::new(clock.clone()), 60), clock)
    }

    #[test]
    fn the_log_keeps_the_newest_entries_up_to_its_bound() {
        let (mut log, clock) = log();
        for index in 0..ACTIVITY_BOUND + 3 {
            log.push(Level::Info, format!("entry {index}"));
            clock.advance(TimeSpan::from_secs(1));
        }
        assert_eq!(log.len(), ACTIVITY_BOUND);
        assert_eq!(log.dropped(), 3);
        assert_eq!(
            log.newest_first().next().unwrap().text,
            format!("entry {}", ACTIVITY_BOUND + 2)
        );
        assert_eq!(log.newest_first().last().unwrap().text, "entry 3");
    }

    #[test]
    fn entries_carry_local_time_and_copy_with_their_date() {
        let (mut log, _clock) = log();
        log.push(Level::Warning, "The recorder is not running.");
        assert_eq!(log.newest_first().next().unwrap().time, "14:00:00", "UTC+1");
        assert_eq!(log.to_text(), "2026-11-07 14:00:00 Warning: The recorder is not running.\n");
    }
}

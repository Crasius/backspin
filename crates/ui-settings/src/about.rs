//! What the About page tells of the running build: its version and the day it was built (the commit
//! goes only into what Copy version copies), the app's own licence and the third-party notices it
//! ships with.
//!
//! The app hands all of it over in [`Setup::about`](crate::Setup): the version is the workspace's,
//! the commit and the day come from the release build's variables (`bsp-app`'s build script), the
//! two texts are the files it embeds, `LICENSE` and `assets/notices/THIRD-PARTY-NOTICES.txt`. A
//! build without the variables (a test, `cargo run`) is a "Local build". The notices are read
//! into packages ([`notices`]) the first time the page asks, not at start.
//!
//! The build also names its channel ([`Channel`]): the direct download asks for a tip, the store
//! build never does.

pub(crate) mod notices;

use std::cell::OnceCell;
use std::fmt::Write as _;

use bsp_model::time::CivilTime;

use crate::logic::lists;

/// The running build and the texts the page shows (module doc).
pub struct About {
    build: Build,
    licence: &'static str,
    notices: &'static str,
    parsed: OnceCell<notices::Notices>,
}

impl About {
    /// `licence` is the app's own licence text, `notices` the third-party notices file.
    pub const fn new(build: Build, licence: &'static str, notices: &'static str) -> Self {
        Self { build, licence, notices, parsed: OnceCell::new() }
    }

    pub(crate) const fn build(&self) -> &Build {
        &self.build
    }

    /// The app's own licence text.
    pub(crate) const fn licence(&self) -> &'static str {
        self.licence
    }

    /// The whole notices file, for Copy all.
    pub(crate) const fn notices_text(&self) -> &'static str {
        self.notices
    }

    /// The notices as packages, read once.
    pub(crate) fn notices(&self) -> &notices::Notices {
        self.parsed.get_or_init(|| notices::parse(self.notices))
    }
}

/// The channel a build is made for. The direct download asks for a tip: the Settings sidebar's
/// "Buy me a coffee" and the Games page's "Leave a tip". The store build, which shows no tip link,
/// asks for neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channel {
    #[default]
    Direct,
    Store,
}

impl Channel {
    /// The channel the build script hands over (`BSP_CHANNEL`: `store`, or `direct` or unset for
    /// the direct download; the script refuses any other value).
    pub fn from_build(value: Option<&str>) -> Self {
        match value {
            Some("store") => Self::Store,
            _ => Self::Direct,
        }
    }

    /// Whether the app may ask for a tip.
    pub const fn asks_for_tips(self) -> bool {
        matches!(self, Self::Direct)
    }
}

/// Whether the build `page` shows may ask for a tip ([`Channel`]): the shell shows the sidebar's
/// support link by it, the Games page its note.
pub fn asks_for_tips(page: &crate::SettingsPage) -> bool {
    page.about.build().channel().asks_for_tips()
}

/// The version and where the build came from (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Build {
    version: &'static str,
    commit: Option<&'static str>,
    date: Option<CivilTime>,
    channel: Channel,
}

impl Build {
    /// The build of `version` from `commit` (the short hash) on `date` (`YYYY-MM-DD`), for the
    /// direct download; a date of another form counts as none.
    pub fn new(version: &'static str, commit: Option<&'static str>, date: Option<&str>) -> Self {
        let commit = commit.filter(|commit| !commit.is_empty());
        Self { version, commit, date: date.and_then(parse_date), channel: Channel::Direct }
    }

    /// This build, made for `channel`.
    #[must_use]
    pub const fn for_channel(self, channel: Channel) -> Self {
        Self { channel, ..self }
    }

    /// The channel this build is made for.
    pub const fn channel(&self) -> Channel {
        self.channel
    }

    pub(crate) const fn version(&self) -> &'static str {
        self.version
    }

    /// "Built 20 November 2026", or "Local build" without a day; the commit stays out of sight
    /// and goes to bug reports with [`Self::copy_line`].
    pub(crate) fn line(&self) -> String {
        match self.date {
            Some(date) => format!("Built {}", lists::date_words(date)),
            None => "Local build".to_owned(),
        }
    }

    /// The one line Copy version puts on the clipboard for a bug report:
    /// "Backspin 0.3.0, built 2026-11-20, commit a3f91c2e0".
    pub(crate) fn copy_line(&self) -> String {
        let mut line = format!("Backspin {}", self.version);
        if let Some(date) = self.date {
            let _infallible =
                write!(line, ", built {:04}-{:02}-{:02}", date.year, date.month, date.day);
        }
        match self.commit {
            Some(commit) => {
                let _infallible = write!(line, ", commit {commit}");
            }
            None if self.date.is_none() => line.push_str(", local build"),
            None => {}
        }
        line
    }
}

/// `YYYY-MM-DD` as a day; `None` for anything else.
fn parse_date(text: &str) -> Option<CivilTime> {
    let mut parts = text.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let is_form = parts.next().is_none() && year.len() == 4 && month.len() == 2 && day.len() == 2;
    let date = CivilTime {
        year: year.parse().ok()?,
        month: month.parse().ok()?,
        day: day.parse().ok()?,
        hour: 0,
        minute: 0,
        second: 0,
        millis: 0,
    };
    let is_day = (1..=12).contains(&date.month) && (1..=31).contains(&date.day);
    (is_form && is_day).then_some(date)
}

#[cfg(test)]
mod tests {
    use super::{Build, Channel};

    /// Only `store` makes the store build; it asks for no tip, the direct download does.
    #[test]
    fn only_the_direct_download_asks_for_tips() {
        assert_eq!(Channel::from_build(None), Channel::Direct);
        assert_eq!(Channel::from_build(Some("direct")), Channel::Direct);
        assert_eq!(Channel::from_build(Some("store")), Channel::Store);
        assert!(Channel::Direct.asks_for_tips());
        assert!(!Channel::Store.asks_for_tips());
        let build = Build::new("0.3.0", None, None);
        assert_eq!(build.channel(), Channel::Direct);
        assert_eq!(build.for_channel(Channel::Store).channel(), Channel::Store);
    }

    #[test]
    fn a_build_names_its_day_and_commit_and_a_local_build_says_so() {
        let shipped = Build::new("0.3.0", Some("a3f91c2e0"), Some("2026-11-20"));
        assert_eq!(shipped.line(), "Built 20 November 2026");
        assert_eq!(shipped.copy_line(), "Backspin 0.3.0, built 2026-11-20, commit a3f91c2e0");
        let local = Build::new("0.3.0", None, None);
        assert_eq!(local.line(), "Local build");
        assert_eq!(local.copy_line(), "Backspin 0.3.0, local build");
        for wrong in ["2026-13-01", "20-11-2026", "2026-11-20-1", "", "2026-1-20"] {
            assert_eq!(Build::new("0.3.0", None, Some(wrong)).line(), "Local build", "{wrong}");
        }
    }
}

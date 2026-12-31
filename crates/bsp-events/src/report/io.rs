//! The I/O a game's fetch runs over (`bsp_integration::ReportIo`): the only implementation
//! outside tests. A game's crate names what it wants; this module checks every call before
//! anything is opened and then opens it (`super::net` for the two network steps).
//!
//! - **A file** lies below a root the machinery finds (`ReportRoot::LocalAppData`: the user's
//!   `AppData\Local`, as the log source finds it). Its path comes as names, one per folder and
//!   the file's: at most [`MAX_PATH_PARTS`], none empty, none with a separator, a colon (a
//!   drive or a stream), a wildcard or a control character, none ending in a dot or a space (so
//!   no `..`). Only the one the game's description names is opened (`ReportDef::file`), which the
//!   user can read there. It is opened for reading with full sharing, read up to [`MAX_FILE`] and
//!   must be UTF-8; a longer one fails. Never written.
//! - **Loopback**: a port that is not 0, a path as below, one header as below, and only for a
//!   provider that declares its loopback root (`ReportDef::loopback_root`). A 200 returns its
//!   body; 401 and 403 are refused credentials (`ReportError::Denied`); anything else fails.
//! - **HTTPS**: `host` is one of `ReportDef::hosts`, compared exactly, so only declared hosts
//!   are ever dialled; `path` starts with `/`, is printable ASCII without a space and at most
//!   [`MAX_URL_PATH`] bytes; at most [`MAX_HEADERS`] headers, each name a token of letters,
//!   digits and `-`, each value printable ASCII (so no line break) of at most
//!   [`MAX_HEADER_VALUE`] bytes. The answer comes back with whatever status it has.
//! - **Texts.** A failed step is a `ReportError::Failed` in the user's words, made from the
//!   provider's name and the failure's kind: no path, host, URL, header, body or file text is
//!   in it. What the recorder's log should also know (which check refused, rustls' reason for a
//!   failed handshake) is a note ([`Machinery::take_notes`]), made the same way. The test feeds
//!   a marker secret through every failure and searches both for it.
//! - **A pinned root that does not fit.** Whether a provider's loopback API chains to the
//!   declared root is observed, not assumed: a TLS failure there fails the report with "the
//!   local API's certificate is not the pinned one" and notes rustls' reason, which says
//!   whether the chain reached the root (`UnknownIssuer`) or the handshake's signature failed.
#![warn(clippy::indexing_slicing)]

use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

use bsp_i18n::t;
use bsp_integration::{Answer, HeaderValue, ReportDef, ReportError, ReportIo, ReportRoot, Secret};

use super::net::{self, Internet, Unanswered};
use crate::poll::{GetError, Timeouts};

/// The most bytes of a file that are read (module doc, A file).
pub const MAX_FILE: u64 = 64 << 10;
/// The most names a file's path has.
pub const MAX_PATH_PARTS: usize = 8;
/// The most bytes of a request's path.
pub const MAX_URL_PATH: usize = 512;
/// The most headers of an HTTPS request.
pub const MAX_HEADERS: usize = 8;
/// The most bytes of a header's value.
pub const MAX_HEADER_VALUE: usize = 16 << 10;

/// Which check refused a call (module doc); its words go to the log, never the call's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refused {
    FilePath,
    File,
    Port,
    NoLoopbackRoot,
    Host,
    UrlPath,
    Header,
}

impl Refused {
    fn words(self) -> &'static str {
        match self {
            Self::FilePath => "a file path that is not plain names",
            Self::File => "a file the game does not declare",
            Self::Port => "the loopback port 0",
            Self::NoLoopbackRoot => "a loopback call of a provider without a pinned root",
            Self::Host => "a host the game does not declare",
            Self::UrlPath => "a request path outside our limits",
            Self::Header => "a request header outside our limits",
        }
    }
}

/// Whether `path` is the file the provider declares (module doc, A file).
fn check_file(def: &ReportDef, path: &[&str]) -> Result<(), Refused> {
    check_file_path(path)?;
    if def.file == path { Ok(()) } else { Err(Refused::File) }
}

/// The names of a file's path (module doc, A file).
pub(super) fn check_file_path(parts: &[&str]) -> Result<(), Refused> {
    let plain = |part: &&str| {
        let banned = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
        !part.is_empty() && !part.ends_with(['.', ' ']) && !part.contains(banned)
    };
    let fits = !parts.is_empty() && parts.len() <= MAX_PATH_PARTS && parts.iter().all(plain);
    fits.then_some(()).ok_or(Refused::FilePath)
}

/// A request's path (module doc, HTTPS).
pub(super) fn check_url_path(path: &str) -> Result<(), Refused> {
    let fits = path.starts_with('/')
        && path.len() <= MAX_URL_PATH
        && path.bytes().all(|byte| byte.is_ascii_graphic());
    fits.then_some(()).ok_or(Refused::UrlPath)
}

/// One request header (module doc, HTTPS).
pub(super) fn check_header(name: &str, value: &str) -> Result<(), Refused> {
    let token = !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    let printable = value.len() <= MAX_HEADER_VALUE
        && value.bytes().all(|byte| byte.is_ascii_graphic() || byte == b' ');
    (token && printable).then_some(()).ok_or(Refused::Header)
}

/// Whether `host` is one the provider declares (module doc, HTTPS).
pub(super) fn check_host(def: &ReportDef, host: &str) -> Result<(), Refused> {
    def.hosts.contains(&host).then_some(()).ok_or(Refused::Host)
}

/// The I/O of one fetch thread (module doc).
pub(super) struct Machinery {
    def: &'static ReportDef,
    /// The user's `AppData\Local`, when it is known.
    local_app_data: Option<PathBuf>,
    /// Made with the first HTTPS call and kept for the thread.
    internet: Option<Internet>,
    /// The loopback step's.
    timeouts: Timeouts,
    notes: Vec<String>,
}

impl Machinery {
    pub(super) fn new(def: &'static ReportDef) -> Self {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        Self {
            def,
            local_app_data: local.filter(|root| root.is_absolute()),
            internet: None,
            timeouts: Timeouts::LOOPBACK,
            notes: Vec::new(),
        }
    }

    /// The I/O with the parts a test brings: its own root folder and HTTPS client, and no
    /// timeouts.
    #[cfg(test)]
    pub(super) fn with(
        def: &'static ReportDef,
        local_app_data: Option<PathBuf>,
        internet: Option<Internet>,
    ) -> Self {
        Self { def, local_app_data, internet, timeouts: Timeouts::NONE, notes: Vec::new() }
    }

    /// What the recorder's log should know of the calls so far (module doc, Texts).
    pub(super) fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// A failure of the kind `note`, as the user reads it in `words`.
    fn fail(&mut self, note: String, words: String) -> ReportError {
        self.notes.push(note);
        ReportError::Failed(words)
    }

    fn refuse(&mut self, refused: Refused) -> ReportError {
        let provider = self.def.provider;
        self.fail(format!("refused {}", refused.words()), t!("report.not_asked", provider))
    }

    fn file_failed(&mut self, why: &str) -> ReportError {
        let provider = self.def.provider;
        self.fail(format!("a file {why}"), t!("report.file_unread", provider))
    }

    fn unanswered(&mut self, step: &str, error: Unanswered) -> ReportError {
        let provider = self.def.provider;
        let (kind, words) = match error {
            Unanswered::NoConnection => ("no connection", t!("report.no_connection", provider)),
            Unanswered::TimedOut => ("a timeout", t!("report.no_connection", provider)),
            Unanswered::Tls(reason) => {
                self.notes.extend(reason.map(|reason| format!("{step}: TLS: {reason}")));
                ("a TLS failure", t!("report.not_secure", provider))
            }
            Unanswered::Unreadable => {
                ("an answer outside our limits", t!("report.answer_unread", provider))
            }
            Unanswered::Unsendable => {
                ("a request that could not be sent", t!("report.unsendable", provider))
            }
        };
        self.fail(format!("{step}: {kind}"), words)
    }
}

impl ReportIo for Machinery {
    fn read_file(&mut self, root: ReportRoot, path: &[&str]) -> Result<String, ReportError> {
        check_file(self.def, path).map_err(|refused| self.refuse(refused))?;
        let folder = match root {
            ReportRoot::LocalAppData => self.local_app_data.clone(),
        };
        let Some(folder) = folder else {
            return Err(self.file_failed("has no known root folder"));
        };
        let file = path.iter().fold(folder, |file, part| file.join(part));
        let mut bytes = Vec::new();
        // `File::open` shares reading, writing and deleting: the provider's client goes on.
        let read = File::open(file)
            .and_then(|file| file.take(MAX_FILE + 1).read_to_end(&mut bytes))
            .map_err(|error| error.kind());
        match read {
            Err(kind) => Err(self.file_failed(&format!("did not open or read ({kind})"))),
            Ok(_) if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_FILE => {
                Err(self.file_failed("is too long"))
            }
            Ok(_) => String::from_utf8(bytes).map_err(|_| self.file_failed("is no UTF-8 text")),
        }
    }

    fn loopback_get(
        &mut self,
        port: u16,
        path: &str,
        header: (&str, &Secret),
    ) -> Result<Vec<u8>, ReportError> {
        let (name, value) = (header.0, header.1.expose());
        let checked = if port == 0 { Err(Refused::Port) } else { Ok(()) }
            .and_then(|()| check_url_path(path))
            .and_then(|()| check_header(name, value));
        checked.map_err(|refused| self.refuse(refused))?;
        let Some(root) = self.def.loopback_root else {
            return Err(self.refuse(Refused::NoLoopbackRoot));
        };
        let provider = self.def.provider;
        match net::loopback_get((port, root), path, (name, value), self.timeouts) {
            Ok(body) => Ok(body),
            Err(GetError::Status(401 | 403)) => Err(ReportError::Denied),
            Err(GetError::Status(status)) => Err(self
                .fail(format!("loopback: status {status}"), t!("report.local_refused", provider))),
            Err(GetError::Unreachable | GetError::Late) => {
                Err(self
                    .fail("loopback: no answer".to_owned(), t!("report.local_silent", provider)))
            }
            Err(GetError::Malformed) => Err(self.fail(
                "loopback: an answer outside our limits".to_owned(),
                t!("report.local_refused", provider),
            )),
            Err(GetError::Tls(reason)) => Err(self.fail(
                format!("loopback: TLS: {reason}"),
                t!("report.local_certificate").to_owned(),
            )),
        }
    }

    fn get(
        &mut self,
        host: &str,
        path: &str,
        headers: &[(&str, HeaderValue<'_>)],
    ) -> Result<Answer, ReportError> {
        let count = if headers.len() <= MAX_HEADERS { Ok(()) } else { Err(Refused::Header) };
        let checked =
            check_host(self.def, host).and_then(|()| check_url_path(path)).and(count).and_then(
                |()| headers.iter().try_for_each(|(name, value)| check_header(name, value.text())),
            );
        checked.map_err(|refused| self.refuse(refused))?;
        let answer = self.internet.get_or_insert_with(Internet::new).get(host, path, headers);
        answer.map_err(|error| self.unanswered("https", error))
    }
}

#[cfg(test)]
#[path = "io_tests.rs"]
mod tests;

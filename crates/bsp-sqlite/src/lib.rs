//! The `SQLite` Windows ships, `winsqlite3.dll` in System32, behind safe calls: "the `SQLite`
//! library provided with Windows 10" \[docs: the description of the `NuGet` package
//! `SQLitePCLRaw.provider.winsqlite3`\]. The library's catalogue (`bsp_store::library::catalogue`)
//! and the question to a game's own database (`bsp_events::stats_files`) stand on it.
//!
//! **Why the system's.** A bundled `SQLite` would compile a C library into the recorder, the app
//! and the add-on host (rule `rust`, Dependencies: no native library ships, footprint is a
//! feature); the system's is a system DLL like every other they call, and its pages are shared by
//! all three.
//!
//! - **A database** is one connection. It may move to another thread but serves one at a time
//!   ([`Database`] is `Send`, not `Sync`), so a caller with several threads puts it behind a lock.
//! - **Busy.** What another connection locks is waited for up to the caller's time
//!   (`sqlite3_busy_timeout`); then the call fails with an error that says so
//!   ([`Error::is_busy`]), and the caller decides what that means.
//! - **Values** are bound for the length of one call and never copied by `SQLite`: a statement
//!   lets go of them before [`Statement::rows`] returns.
//! - **Paths** go in as UTF-8, the only names `sqlite3_open_v2` takes. A path that is no Unicode
//!   is an error.

use std::fmt;

mod platform;

pub use platform::{Database, Row, Statement};

/// How a database is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// To read only: no statement can write, and no journal or other file appears beside a
    /// database that has none.
    Read,
    /// To read and write; a missing file is made.
    Write,
}

/// A value of a statement's parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    Null,
    Integer(i64),
    Text(&'a str),
    Blob(&'a [u8]),
}

impl From<i64> for Value<'_> {
    fn from(number: i64) -> Self {
        Self::Integer(number)
    }
}

impl<'a> From<&'a str> for Value<'a> {
    fn from(text: &'a str) -> Self {
        Self::Text(text)
    }
}

impl<'a> From<&'a [u8]> for Value<'a> {
    fn from(bytes: &'a [u8]) -> Self {
        Self::Blob(bytes)
    }
}

impl<'a, T: Into<Value<'a>>> From<Option<T>> for Value<'a> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Null, Into::into)
    }
}

/// What `SQLite` said of a call that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// `SQLite`'s result code, the extended one; 0 for a refusal of this crate.
    code: i32,
    message: String,
}

/// The primary result codes this crate tells apart \[docs: sqlite.org/rescode.html\]; an extended
/// code holds its primary one in the low byte.
const BUSY: i32 = 5;
const LOCKED: i32 = 6;
const CORRUPT: i32 = 11;
const NOT_A_DATABASE: i32 = 26;

impl Error {
    pub(crate) fn new(code: i32, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }

    /// What a caller says of a file whose tables are whole and hold what none of its own would:
    /// it is damaged, and `message` says how.
    pub fn damaged(message: impl Into<String>) -> Self {
        Self::new(CORRUPT, message)
    }

    /// What a caller says that does not take an answer of `SQLite`: `message` says why.
    pub fn refused(message: impl Into<String>) -> Self {
        Self::new(0, message)
    }

    fn primary(&self) -> i32 {
        self.code & 0xFF
    }

    /// Another connection held the database for longer than the caller's time.
    pub fn is_busy(&self) -> bool {
        matches!(self.primary(), BUSY | LOCKED)
    }

    /// The file is damaged or no database at all.
    pub fn is_damaged(&self) -> bool {
        matches!(self.primary(), CORRUPT | NOT_A_DATABASE)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            0 => f.write_str(&self.message),
            code => write!(f, "{} (SQLite error {code})", self.message),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

//! One question to a game's `SQLite` database (`crate::stats_files`, The history), through the
//! `SQLite` Windows ships: `winsqlite3.dll` in System32, "the `SQLite` library provided with
//! Windows 10" \[docs: the description of the `NuGet` package `SQLitePCLRaw.provider.winsqlite3`\].
//! Whether every Windows 11 edition has it is not tested; the recorder imports it like its other
//! system DLLs, so it would not start without it. Why not a crate: a bundled `SQLite` would compile
//! a C library into the recorder for one statement per session (rule `rust`, Dependencies: no
//! native library ships, footprint is a feature); the system's is a system DLL like every other the
//! recorder calls.
//!
//! - **Read-only.** The database is opened with `SQLITE_OPEN_READONLY` and nothing else, so no
//!   statement can write, and `SQLite` creates no journal or other file beside it. The game's
//!   own writes are safe from it: it takes the shared lock every reader takes, for the time of
//!   the one statement, and holds no handle between two questions.
//! - **Busy.** While the game commits, the database is locked for a moment; the question waits
//!   up to the caller's time for it (`sqlite3_busy_timeout`) and then fails, and the caller
//!   decides what a failure means.
//! - **The calls** are the C interface as `sqlite3.h` declares it \[docs: sqlite.org/c3ref\];
//!   on x64 `winsqlite3.dll` exports them with the one calling convention there is. Bound texts
//!   are passed as `SQLITE_STATIC` (a null destructor): they outlive the statement here.
#![expect(
    unsafe_code,
    reason = "the C calls of the system's SQLite; each block is one documented call"
)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr;
use std::time::Duration;

use bsp_integration::HistoryValue;

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
/// `sqlite3_column_type` of a `NULL`.
const SQLITE_NULL: c_int = 5;
const SQLITE_OPEN_READONLY: c_int = 0x1;

/// `sqlite3`: a database connection, only ever behind a pointer.
#[repr(C)]
struct RawConnection {
    _opaque: [u8; 0],
}

/// `sqlite3_stmt`: a prepared statement, only ever behind a pointer.
#[repr(C)]
struct RawStatement {
    _opaque: [u8; 0],
}

/// `sqlite3_destructor_type`; `None` is `SQLITE_STATIC`.
type Destructor = Option<unsafe extern "system" fn(*mut c_void)>;

#[link(name = "winsqlite3", kind = "raw-dylib")]
unsafe extern "system" {
    fn sqlite3_open_v2(
        filename: *const c_char,
        connection: *mut *mut RawConnection,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close(connection: *mut RawConnection) -> c_int;
    fn sqlite3_busy_timeout(connection: *mut RawConnection, millis: c_int) -> c_int;
    fn sqlite3_errmsg(connection: *mut RawConnection) -> *const c_char;
    fn sqlite3_prepare_v2(
        connection: *mut RawConnection,
        sql: *const c_char,
        bytes: c_int,
        statement: *mut *mut RawStatement,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_bind_text(
        statement: *mut RawStatement,
        index: c_int,
        text: *const c_char,
        bytes: c_int,
        destructor: Destructor,
    ) -> c_int;
    fn sqlite3_bind_int64(statement: *mut RawStatement, index: c_int, value: i64) -> c_int;
    fn sqlite3_step(statement: *mut RawStatement) -> c_int;
    fn sqlite3_column_type(statement: *mut RawStatement, column: c_int) -> c_int;
    fn sqlite3_column_double(statement: *mut RawStatement, column: c_int) -> f64;
    fn sqlite3_finalize(statement: *mut RawStatement) -> c_int;
    #[cfg(test)]
    fn sqlite3_exec(
        connection: *mut RawConnection,
        sql: *const c_char,
        callback: *const c_void,
        argument: *mut c_void,
        error: *mut *mut c_char,
    ) -> c_int;
}

/// An open connection; closed when dropped.
struct Connection(*mut RawConnection);

impl Connection {
    /// Opens the database at `path` with `flags`.
    fn open(path: &Path, flags: c_int) -> Result<Self, String> {
        let name = path.to_str().ok_or("its path is no Unicode")?;
        let name = CString::new(name).map_err(|_| "its path holds a NUL")?;
        let mut raw = ptr::null_mut();
        // SAFETY: `name` is a NUL-terminated UTF-8 string and `raw` a writable pointer, both
        // alive for the call; a null VFS name asks for the default one.
        let code = unsafe { sqlite3_open_v2(name.as_ptr(), &raw mut raw, flags, ptr::null()) };
        // SQLite hands out a connection even when the open failed, to read the error from; it
        // is closed like any other when this value drops.
        let connection = Self(raw);
        if code == SQLITE_OK && !raw.is_null() {
            Ok(connection)
        } else {
            Err(connection.error(code))
        }
    }

    /// What the connection says of its last failed call, with the call's result `code`.
    fn error(&self, code: c_int) -> String {
        if self.0.is_null() {
            return format!("SQLite error {code}");
        }
        // SAFETY: the connection is this value's own, open until it drops.
        let message = unsafe { sqlite3_errmsg(self.0) };
        if message.is_null() {
            return format!("SQLite error {code}");
        }
        // SAFETY: `sqlite3_errmsg` returns a NUL-terminated string that stays valid until the
        // connection's next call; it is copied before that.
        let message = unsafe { CStr::from_ptr(message) };
        format!("{} (SQLite error {code})", message.to_string_lossy())
    }

    /// `code`, or what the connection says of it when it is no `SQLITE_OK`.
    fn check(&self, code: c_int) -> Result<(), String> {
        if code == SQLITE_OK { Ok(()) } else { Err(self.error(code)) }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: the pointer is the one `sqlite3_open_v2` set, closed only here; closing a null
        // pointer does nothing. Every statement of the connection was finalized before, as each
        // is dropped before its connection.
        unsafe { sqlite3_close(self.0) };
    }
}

/// A prepared statement of a connection that outlives it; finalized when dropped.
struct Statement(*mut RawStatement);

impl Drop for Statement {
    fn drop(&mut self) {
        // SAFETY: the pointer is the one `sqlite3_prepare_v2` set, finalized only here;
        // finalizing a null pointer does nothing.
        unsafe { sqlite3_finalize(self.0) };
    }
}

/// The first value of the first row that `statement` returns from the database at `database`,
/// as a number; `None` when it returns no row or a `NULL`. The statement's parameters are
/// `values` in their order. A database another program has locked is waited for up to `busy`
/// (module doc).
pub(crate) fn first_number(
    database: &Path,
    statement: &str,
    values: &[HistoryValue],
    busy: Duration,
) -> Result<Option<f64>, String> {
    let connection = Connection::open(database, SQLITE_OPEN_READONLY)?;
    let millis = c_int::try_from(busy.as_millis()).unwrap_or(c_int::MAX);
    // SAFETY: the connection is open.
    connection.check(unsafe { sqlite3_busy_timeout(connection.0, millis) })?;
    let sql = CString::new(statement).map_err(|_| "the statement holds a NUL")?;
    let mut raw = ptr::null_mut();
    // SAFETY: the connection is open, `sql` is NUL-terminated (-1: read up to the NUL), `raw` is
    // a writable pointer, and a null tail pointer is allowed.
    let prepared = unsafe {
        sqlite3_prepare_v2(connection.0, sql.as_ptr(), -1, &raw mut raw, ptr::null_mut())
    };
    let prepared_statement = Statement(raw);
    connection.check(prepared)?;
    for (index, value) in (1..).zip(values) {
        let bound = match value {
            HistoryValue::Text(text) => {
                let bytes = c_int::try_from(text.len()).map_err(|_| "a value is too long")?;
                // SAFETY: the statement is prepared; `text` is readable for `bytes` bytes and
                // outlives the statement, which is what a null destructor (SQLITE_STATIC) asks.
                unsafe {
                    sqlite3_bind_text(
                        prepared_statement.0,
                        index,
                        text.as_ptr().cast(),
                        bytes,
                        None,
                    )
                }
            }
            // SAFETY: the statement is prepared.
            HistoryValue::Integer(number) => unsafe {
                sqlite3_bind_int64(prepared_statement.0, index, *number)
            },
        };
        connection.check(bound)?;
    }
    // SAFETY: the statement is prepared and its parameters are bound.
    match unsafe { sqlite3_step(prepared_statement.0) } {
        SQLITE_DONE => Ok(None),
        SQLITE_ROW => {
            // SAFETY: the step returned a row; column 0 is its first value.
            if unsafe { sqlite3_column_type(prepared_statement.0, 0) } == SQLITE_NULL {
                return Ok(None);
            }
            // SAFETY: as above; SQLite converts the value to a number.
            Ok(Some(unsafe { sqlite3_column_double(prepared_statement.0, 0) }))
        }
        code => Err(connection.error(code)),
    }
}

/// Makes or changes the database at `database` with `script`, for a test's own database.
#[cfg(test)]
pub(crate) fn run_script(database: &Path, script: &str) -> Result<(), String> {
    const SQLITE_OPEN_READWRITE: c_int = 0x2;
    const SQLITE_OPEN_CREATE: c_int = 0x4;
    let connection = Connection::open(database, SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE)?;
    let sql = CString::new(script).map_err(|_| "the script holds a NUL")?;
    // SAFETY: the connection is open and `sql` NUL-terminated; no callback, no argument and no
    // error string are asked for.
    let code = unsafe {
        sqlite3_exec(connection.0, sql.as_ptr(), ptr::null(), ptr::null_mut(), ptr::null_mut())
    };
    connection.check(code)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// Nothing else holds the database, so no question waits for it.
    const BUSY: Duration = Duration::ZERO;

    /// A statement reads its first value with its parameters bound, a `NULL` and no row are
    /// none, a missing database, a broken statement and a write are errors, and the database
    /// stays as it was.
    #[test]
    fn a_question_reads_one_number_and_cannot_write() {
        let dir = std::env::temp_dir().join(format!("bsp-events-{}-sqlite", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let database = dir.join("runs.db");
        let missing = first_number(&database, "SELECT 1", &[], BUSY);
        assert!(missing.is_err_and(|why| why.contains("SQLite error")), "no file is made");
        assert!(!database.exists());
        run_script(
            &database,
            "CREATE TABLE runs(task TEXT, mode INTEGER, score INTEGER);
             INSERT INTO runs VALUES ('a', 1, 10), ('a', 1, 30), ('a', 2, 99), ('b', 1, 50);",
        )
        .unwrap();
        let ask = |statement: &str, task: &str, mode| {
            let values = [HistoryValue::Text(task.to_owned()), HistoryValue::Integer(mode)];
            first_number(&database, statement, &values, BUSY)
        };
        let best = "SELECT max(score) FROM runs WHERE task = ?1 AND mode = ?2";
        assert_eq!(ask(best, "a", 1), Ok(Some(30.0)));
        assert_eq!(ask(best, "c", 1), Ok(None), "max over no row is NULL");
        let rows = "SELECT score FROM runs WHERE task = ?1 AND mode = ?2";
        assert_eq!(ask(rows, "c", 1), Ok(None), "no row");
        assert!(ask("SELECT nothing FROM runs WHERE ?1 = ?2", "a", 1).is_err());
        let write = ask("DELETE FROM runs WHERE task = ?1 AND mode = ?2", "a", 1);
        assert!(write.is_err_and(|why| why.contains("readonly")), "opened read-only");
        assert_eq!(ask(best, "a", 1), Ok(Some(30.0)), "nothing was deleted");
        let names: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["runs.db"], "no journal beside it");
        fs::remove_dir_all(&dir).unwrap();
    }
}

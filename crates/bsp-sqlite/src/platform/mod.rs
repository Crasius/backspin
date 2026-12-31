//! The calls into `winsqlite3.dll`, the C interface as `sqlite3.h` declares it \[docs:
//! sqlite.org/c3ref\]; on x64 the DLL exports it with the one calling convention there is.
//!
//! Bound texts and blobs are passed as `SQLITE_STATIC` (a null destructor): they are borrowed for
//! the whole of [`Statement::rows`], which clears them before it returns.
#![expect(
    unsafe_code,
    reason = "the C calls of the system's SQLite; each block is one documented call"
)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::marker::PhantomData;
use std::path::Path;
use std::ptr;
use std::slice;
use std::time::Duration;

use crate::{Access, Error, Value};

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
/// `sqlite3_column_type` of a `NULL`.
const SQLITE_NULL: c_int = 5;
const SQLITE_OPEN_READONLY: c_int = 0x1;
const SQLITE_OPEN_READWRITE: c_int = 0x2;
const SQLITE_OPEN_CREATE: c_int = 0x4;
/// Result codes come with their detail (`SQLITE_BUSY_SNAPSHOT`, `SQLITE_IOERR_WRITE`).
const SQLITE_OPEN_EXRESCODE: c_int = 0x0200_0000;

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
    fn sqlite3_exec(
        connection: *mut RawConnection,
        sql: *const c_char,
        callback: *const c_void,
        argument: *mut c_void,
        error: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_prepare_v2(
        connection: *mut RawConnection,
        sql: *const c_char,
        bytes: c_int,
        statement: *mut *mut RawStatement,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_bind_null(statement: *mut RawStatement, index: c_int) -> c_int;
    fn sqlite3_bind_int64(statement: *mut RawStatement, index: c_int, value: i64) -> c_int;
    fn sqlite3_bind_text(
        statement: *mut RawStatement,
        index: c_int,
        text: *const c_char,
        bytes: c_int,
        destructor: Destructor,
    ) -> c_int;
    fn sqlite3_bind_blob(
        statement: *mut RawStatement,
        index: c_int,
        blob: *const c_void,
        bytes: c_int,
        destructor: Destructor,
    ) -> c_int;
    fn sqlite3_step(statement: *mut RawStatement) -> c_int;
    fn sqlite3_reset(statement: *mut RawStatement) -> c_int;
    fn sqlite3_clear_bindings(statement: *mut RawStatement) -> c_int;
    fn sqlite3_column_type(statement: *mut RawStatement, column: c_int) -> c_int;
    fn sqlite3_column_int64(statement: *mut RawStatement, column: c_int) -> i64;
    fn sqlite3_column_double(statement: *mut RawStatement, column: c_int) -> f64;
    fn sqlite3_column_blob(statement: *mut RawStatement, column: c_int) -> *const c_void;
    fn sqlite3_column_bytes(statement: *mut RawStatement, column: c_int) -> c_int;
    fn sqlite3_finalize(statement: *mut RawStatement) -> c_int;
    #[cfg(test)]
    fn sqlite3_threadsafe() -> c_int;
}

/// An open database: one connection, closed when dropped (crate doc, A database).
#[derive(Debug)]
pub struct Database(*mut RawConnection);

// SAFETY: a connection may be used from any thread as long as no two use it at once, in every
// threading mode of SQLite but the single-thread one [docs: sqlite.org/threadsafe.html], which
// Windows' build is not (a test asks it). The type is not `Sync`, so safe code never uses it from
// two threads at once.
unsafe impl Send for Database {}

impl Database {
    /// Opens the database at `path`; what another connection locks is waited for up to `busy`
    /// (crate doc, Busy).
    pub fn open(path: &Path, access: Access, busy: Duration) -> Result<Self, Error> {
        let name = path.to_str().ok_or_else(|| Error::new(0, "its path is no Unicode"))?;
        let name = terminated(name)?;
        let flags = match access {
            Access::Read => SQLITE_OPEN_READONLY,
            Access::Write => SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE,
        };
        let flags = flags | SQLITE_OPEN_EXRESCODE;
        let mut raw = ptr::null_mut();
        // SAFETY: `name` is a NUL-terminated UTF-8 string and `raw` a writable pointer, both
        // alive for the call; a null VFS name asks for the default one.
        let code = unsafe { sqlite3_open_v2(name.as_ptr(), &raw mut raw, flags, ptr::null()) };
        // SQLite hands out a connection even when the open failed, to read the error from; it
        // is closed like any other when this value drops.
        let database = Self(raw);
        if code != SQLITE_OK || raw.is_null() {
            return Err(database.error(code));
        }
        let millis = c_int::try_from(busy.as_millis()).unwrap_or(c_int::MAX);
        // SAFETY: the connection is open.
        database.check(unsafe { sqlite3_busy_timeout(database.0, millis) })?;
        Ok(database)
    }

    /// Runs the statements of `sql`, one after another, whatever rows they return.
    pub fn run(&self, sql: &str) -> Result<(), Error> {
        let sql = terminated(sql)?;
        // SAFETY: the connection is open and `sql` NUL-terminated; no callback, no argument and
        // no error string are asked for.
        let code = unsafe {
            sqlite3_exec(self.0, sql.as_ptr(), ptr::null(), ptr::null_mut(), ptr::null_mut())
        };
        self.check(code)
    }

    /// The one statement `sql`, ready to run.
    pub fn prepare(&self, sql: &str) -> Result<Statement<'_>, Error> {
        let sql = terminated(sql)?;
        let mut raw = ptr::null_mut();
        // SAFETY: the connection is open, `sql` is NUL-terminated (-1: read up to the NUL), `raw`
        // is a writable pointer, and a null tail pointer is allowed.
        let code =
            unsafe { sqlite3_prepare_v2(self.0, sql.as_ptr(), -1, &raw mut raw, ptr::null_mut()) };
        let statement = Statement { raw, database: self };
        self.check(code)?;
        Ok(statement)
    }

    /// Runs `work` as one transaction that takes the write lock at its start, so nothing it read
    /// can change before it writes. An error takes back all of it.
    pub fn write<T, E: From<Error>>(
        &self,
        work: impl FnOnce(&Self) -> Result<T, E>,
    ) -> Result<T, E> {
        self.whole("BEGIN IMMEDIATE", work)
    }

    /// Runs `work` as one transaction that only reads: all of it sees the database as it was at
    /// its first read, whatever others write meanwhile.
    pub fn read<T, E: From<Error>>(
        &self,
        work: impl FnOnce(&Self) -> Result<T, E>,
    ) -> Result<T, E> {
        self.whole("BEGIN", work)
    }

    fn whole<T, E: From<Error>>(
        &self,
        begin: &str,
        work: impl FnOnce(&Self) -> Result<T, E>,
    ) -> Result<T, E> {
        self.run(begin)?;
        let done = work(self).and_then(|done| Ok(self.run("COMMIT").map(|()| done)?));
        if done.is_err() {
            // An error of a serious kind has rolled back by itself, and then this one has nothing
            // to do; the caller hears of the first.
            let _already_back = self.run("ROLLBACK");
        }
        done
    }

    /// What the connection says of its last failed call, with the call's result `code`.
    fn error(&self, code: c_int) -> Error {
        let unnamed = || Error::new(code, "the call failed");
        if self.0.is_null() {
            return unnamed();
        }
        // SAFETY: the connection is this value's own, open until it drops.
        let message = unsafe { sqlite3_errmsg(self.0) };
        if message.is_null() {
            return unnamed();
        }
        // SAFETY: `sqlite3_errmsg` returns a NUL-terminated string that stays valid until the
        // connection's next call; it is copied before that.
        let message = unsafe { CStr::from_ptr(message) };
        Error::new(code, message.to_string_lossy())
    }

    /// `code`, or what the connection says of it when it is no `SQLITE_OK`.
    fn check(&self, code: c_int) -> Result<(), Error> {
        if code == SQLITE_OK { Ok(()) } else { Err(self.error(code)) }
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        // SAFETY: the pointer is the one `sqlite3_open_v2` set, closed only here; closing a null
        // pointer does nothing. Every statement was finalized before, since each borrows its
        // database.
        unsafe { sqlite3_close(self.0) };
    }
}

/// A prepared statement; finalized when dropped.
#[derive(Debug)]
pub struct Statement<'d> {
    raw: *mut RawStatement,
    database: &'d Database,
}

impl Statement<'_> {
    /// Runs the statement with `values` as its parameters, in their order, whatever rows it
    /// returns.
    pub fn run(&mut self, values: &[Value<'_>]) -> Result<(), Error> {
        self.rows(values, |_row| Ok(()))
    }

    /// Runs the statement with `values` as its parameters and hands each row to `each`, whose
    /// error ends the run.
    pub fn rows<E: From<Error>>(
        &mut self,
        values: &[Value<'_>],
        mut each: impl FnMut(&Row<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        let ran = self.bind(values).map_err(E::from).and_then(|()| {
            loop {
                // SAFETY: the statement is prepared and its parameters are bound.
                match unsafe { sqlite3_step(self.raw) } {
                    SQLITE_DONE => return Ok(()),
                    SQLITE_ROW => each(&Row { raw: self.raw, _step: PhantomData })?,
                    code => return Err(self.database.error(code).into()),
                }
            }
        });
        // SAFETY: the statement is prepared; its code repeats the step's, which is returned.
        unsafe { sqlite3_reset(self.raw) };
        // SAFETY: as above; it always answers OK.
        unsafe { sqlite3_clear_bindings(self.raw) };
        ran
    }

    /// The first row as `read` reads it; `None` without one.
    pub fn first<T>(
        &mut self,
        values: &[Value<'_>],
        read: impl Fn(&Row<'_>) -> T,
    ) -> Result<Option<T>, Error> {
        let mut first = None;
        self.rows(values, |row| {
            first.get_or_insert_with(|| read(row));
            Ok::<(), Error>(())
        })?;
        Ok(first)
    }

    fn bind(&mut self, values: &[Value<'_>]) -> Result<(), Error> {
        for (index, value) in (1..).zip(values) {
            let length = |bytes: usize| {
                c_int::try_from(bytes).map_err(|_| Error::new(0, "a value is too long"))
            };
            let code = match value {
                // SAFETY: the statement is prepared.
                Value::Null => unsafe { sqlite3_bind_null(self.raw, index) },
                // SAFETY: the statement is prepared.
                Value::Integer(number) => unsafe { sqlite3_bind_int64(self.raw, index, *number) },
                Value::Text(text) => {
                    let bytes = length(text.len())?;
                    // SAFETY: the statement is prepared; `text` is readable for `bytes` bytes and
                    // outlives the run, whose end clears it (module doc).
                    unsafe { sqlite3_bind_text(self.raw, index, text.as_ptr().cast(), bytes, None) }
                }
                Value::Blob(blob) => {
                    let bytes = length(blob.len())?;
                    // SAFETY: as for a text; an empty slice's pointer is never null, so it binds
                    // an empty blob and no NULL.
                    unsafe { sqlite3_bind_blob(self.raw, index, blob.as_ptr().cast(), bytes, None) }
                }
            };
            self.database.check(code)?;
        }
        Ok(())
    }
}

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        // SAFETY: the pointer is the one `sqlite3_prepare_v2` set, finalized only here;
        // finalizing a null pointer does nothing.
        unsafe { sqlite3_finalize(self.raw) };
    }
}

/// One row of a statement, as long as the statement stands on it.
#[derive(Debug)]
pub struct Row<'s> {
    raw: *mut RawStatement,
    _step: PhantomData<&'s ()>,
}

impl Row<'_> {
    pub fn is_null(&self, column: i32) -> bool {
        // SAFETY: the statement stands on a row; a column out of range answers NULL.
        unsafe { sqlite3_column_type(self.raw, column) == SQLITE_NULL }
    }

    /// The value as a whole number; 0 for a `NULL`.
    pub fn integer(&self, column: i32) -> i64 {
        // SAFETY: the statement stands on a row.
        unsafe { sqlite3_column_int64(self.raw, column) }
    }

    /// The value as a number; 0 for a `NULL`.
    pub fn number(&self, column: i32) -> f64 {
        // SAFETY: the statement stands on a row; SQLite converts the value.
        unsafe { sqlite3_column_double(self.raw, column) }
    }

    /// The bytes of a blob, or a text's UTF-8; none for a `NULL`.
    pub fn bytes(&self, column: i32) -> &[u8] {
        // SAFETY: the statement stands on a row.
        let bytes = unsafe { sqlite3_column_blob(self.raw, column) };
        // SAFETY: as above, and asked after the value itself, as its docs ask.
        let length = unsafe { sqlite3_column_bytes(self.raw, column) };
        let length = usize::try_from(length).unwrap_or(0);
        if bytes.is_null() || length == 0 {
            return &[];
        }
        // SAFETY: SQLite holds `length` bytes at the pointer until the statement's next step,
        // which the row's borrow of `self` rules out: a row is only handed out by reference
        // between two steps. Asking the same column again leaves a blob or a text where it is,
        // since both are read as bytes alone.
        unsafe { slice::from_raw_parts(bytes.cast::<u8>(), length) }
    }

    /// The value as text; an empty one for a `NULL` or what is no UTF-8.
    pub fn text(&self, column: i32) -> &str {
        str::from_utf8(self.bytes(column)).unwrap_or_default()
    }
}

/// `text` as C reads it.
fn terminated(text: &str) -> Result<CString, Error> {
    CString::new(text).map_err(|_| Error::new(0, "it holds a NUL"))
}

/// Whether `SQLite` was built with its mutexes, which [`Database`] being `Send` stands on.
#[cfg(test)]
pub(crate) fn has_mutexes() -> bool {
    // SAFETY: it takes nothing and answers a constant of the build.
    unsafe { sqlite3_threadsafe() != 0 }
}

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use super::*;

/// Nothing else holds the database, or the test wants to hear at once that something does.
const BUSY: Duration = Duration::ZERO;

/// A folder of the test's own, gone when it ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("bsp-sqlite-{test}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn database(&self) -> PathBuf {
        self.0.join("own.db")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _left_for_inspection = fs::remove_dir_all(&self.0);
    }
}

fn numbers(database: &Database) -> Vec<i64> {
    let mut all = Vec::new();
    let mut rows = database.prepare("SELECT number FROM own ORDER BY number").unwrap();
    rows.rows(&[], |row| {
        all.push(row.integer(0));
        Ok::<(), Error>(())
    })
    .unwrap();
    all
}

/// [`Database`] may move between threads only because of this.
#[test]
fn the_systems_sqlite_has_its_mutexes() {
    assert!(platform::has_mutexes());
}

#[test]
fn every_kind_of_value_comes_back_as_it_went_in() {
    let scratch = Scratch::new("values");
    let database = Database::open(&scratch.database(), Access::Write, BUSY).unwrap();
    database.run("CREATE TABLE own(a, b, c, d, e)").unwrap();
    let blob: &[u8] = &[0, 1, 0xFF];
    let values = [Value::Null, i64::MIN.into(), "Zoë\n\"x\"".into(), blob.into(), Value::Blob(&[])];
    database.prepare("INSERT INTO own VALUES (?1, ?2, ?3, ?4, ?5)").unwrap().run(&values).unwrap();
    let read = |row: &Row<'_>| {
        (
            row.is_null(0),
            row.integer(1),
            row.text(2).to_owned(),
            row.bytes(3).to_vec(),
            (row.is_null(4), row.bytes(4).len()),
        )
    };
    let back = database.prepare("SELECT * FROM own").unwrap().first(&[], read).unwrap();
    let own = (true, i64::MIN, "Zoë\n\"x\"".to_owned(), blob.to_vec(), (false, 0));
    assert_eq!(back, Some(own));
    let none = database.prepare("SELECT 1 FROM own WHERE b = ?1").unwrap();
    assert_eq!({ none }.first(&[3.into()], |row| row.integer(0)).unwrap(), None);
}

/// What failed in a transaction leaves nothing of it, and the next one runs.
#[test]
fn a_transaction_is_whole_or_not_there() {
    let scratch = Scratch::new("transaction");
    let database = Database::open(&scratch.database(), Access::Write, BUSY).unwrap();
    database.run("CREATE TABLE own(number INTEGER PRIMARY KEY)").unwrap();
    let failed = database.write(|own| {
        own.run("INSERT INTO own VALUES (1)")?;
        own.run("INSERT INTO own VALUES (1)")
    });
    assert!(failed.is_err());
    assert_eq!(numbers(&database), [], "the first row went with the second");
    database.write(|own| own.run("INSERT INTO own VALUES (2)")).unwrap();
    assert_eq!(numbers(&database), [2]);
}

/// A reader makes no file and changes none; a writer that finds the database taken hears that it
/// is busy; what is no database says so.
#[test]
fn an_error_says_what_it_was() {
    let scratch = Scratch::new("errors");
    let path = scratch.database();
    assert!(Database::open(&path, Access::Read, BUSY).is_err());
    assert!(!path.exists(), "no file is made");
    let first = Database::open(&path, Access::Write, BUSY).unwrap();
    first.run("CREATE TABLE own(number INTEGER); BEGIN IMMEDIATE").unwrap();
    let second = Database::open(&path, Access::Write, BUSY).unwrap();
    let busy = second.write(|own| own.run("INSERT INTO own VALUES (1)")).unwrap_err();
    assert!(busy.is_busy() && !busy.is_damaged(), "{busy}");
    first.run("COMMIT").unwrap();
    let reader = Database::open(&path, Access::Read, BUSY).unwrap();
    let write = reader.run("INSERT INTO own VALUES (1)").unwrap_err();
    assert!(write.to_string().contains("readonly"), "{write}");

    let foreign = scratch.0.join("foreign.db");
    fs::write(&foreign, [b'x'; 4096]).unwrap();
    let foreign = Database::open(&foreign, Access::Write, BUSY).unwrap();
    let damaged = foreign.run("SELECT * FROM sqlite_schema").unwrap_err();
    assert!(damaged.is_damaged() && !damaged.is_busy(), "{damaged}");
}

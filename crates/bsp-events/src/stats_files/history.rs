//! One question to a game's `SQLite` database (`super`, The history), through the system's
//! `SQLite` (`bsp_sqlite`).
//!
//! - **Read-only.** The database is opened to read and nothing else, so no statement can write,
//!   and no journal or other file appears beside it. The game's own writes are safe from it: it
//!   takes the shared lock every reader takes, for the time of the one statement, and holds no
//!   handle between two questions.
//! - **Busy.** While the game commits, the database is locked for a moment; the question waits
//!   up to the caller's time for it and then fails, and the caller decides what a failure means.

use std::path::Path;
use std::time::Duration;

use bsp_integration::HistoryValue;
use bsp_sqlite::{Access, Database, Error, Value};

/// The first value of the first row that `statement` returns from the database at `database`,
/// as a number; `None` when it returns no row or a `NULL`. The statement's parameters are
/// `values` in their order. A database another program has locked is waited for up to `busy`.
pub(super) fn first_number(
    database: &Path,
    statement: &str,
    values: &[HistoryValue],
    busy: Duration,
) -> Result<Option<f64>, Error> {
    let values: Vec<Value<'_>> = values
        .iter()
        .map(|value| match value {
            HistoryValue::Text(text) => Value::Text(text),
            HistoryValue::Integer(number) => Value::Integer(*number),
        })
        .collect();
    let database = Database::open(database, Access::Read, busy)?;
    let first = database
        .prepare(statement)?
        .first(&values, |row| (!row.is_null(0)).then(|| row.number(0)))?;
    Ok(first.flatten())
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
        let dir = std::env::temp_dir().join(format!("bsp-events-{}-history", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let database = dir.join("runs.db");
        let missing = first_number(&database, "SELECT 1", &[], BUSY).unwrap_err();
        assert!(missing.to_string().contains("SQLite error"), "{missing}");
        assert!(!database.exists(), "no file is made");
        Database::open(&database, Access::Write, BUSY)
            .unwrap()
            .run(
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
        let write = ask("DELETE FROM runs WHERE task = ?1 AND mode = ?2", "a", 1).unwrap_err();
        assert!(write.to_string().contains("readonly"), "opened read-only: {write}");
        assert_eq!(ask(best, "a", 1), Ok(Some(30.0)), "nothing was deleted");
        let names: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["runs.db"], "no journal beside it");
        fs::remove_dir_all(&dir).unwrap();
    }
}

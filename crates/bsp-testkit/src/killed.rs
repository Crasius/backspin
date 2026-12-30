//! A program that dies in the middle of its work: an ignored test of the test program that asks for
//! it, in a process of its own ([`part`]), which says where it is ([`at_work`]) and is killed there
//! ([`killed_at_work`]). Nothing of it runs after that, no destructor either, so what lies on the disk
//! then is what a crash or the task manager leaves.

use std::io::{BufRead as _, BufReader, Read as _};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The folder of a [`part`].
const DIR: &str = "BSP_TEST_DIR";
const AT_WORK: &str = "at work";

/// The ignored test `test` of this test program as a program of its own, which works in `dir`
/// ([`work_dir`]).
pub fn part(test: &str, dir: &Path) -> Command {
    /// `CREATE_NO_WINDOW`.
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut own = Command::new(std::env::current_exe().expect("a test runs in a program"));
    own.args(["--exact", test, "--ignored", "--nocapture"])
        .env(DIR, dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .creation_flags(NO_WINDOW);
    own
}

/// Starts `part` and kills it once it is [`at_work`]. What `look` says just before.
///
/// # Panics
///
/// When the part does not start, or comes to its end.
pub fn killed_at_work<T>(part: &mut Command, look: impl FnOnce() -> T) -> T {
    let mut own = part.spawn().expect("a test program starts once more");
    let mut says = BufReader::new(own.stdout.take().expect("its output is a pipe"));
    let mut line = String::new();
    while !line.contains(AT_WORK) {
        line.clear();
        let read = says.read_line(&mut line).expect("a part says where it is");
        assert_ne!(read, 0, "{part:?} came to its end");
    }
    let seen = look();
    own.kill().expect("a program that waits is killed");
    own.wait().expect("a killed program ends");
    seen
}

/// Where this [`part`] works.
///
/// # Panics
///
/// In a test that nobody started as one.
pub fn work_dir() -> PathBuf {
    std::env::var_os(DIR).expect("another test starts this one").into()
}

/// Says that this [`part`] is in the middle of its work, and waits there for its end.
#[expect(clippy::print_stdout, reason = "the test that started this one reads it")]
pub fn at_work() -> ! {
    println!("{AT_WORK}");
    // It ends with whoever started it, too.
    let _ended = std::io::stdin().read_to_end(&mut Vec::new());
    std::process::exit(1)
}

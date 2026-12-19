use std::time::Duration;

use bsp_model::time::{Clock, QpcClock};
use bsp_testkit::Watchdog;

use super::{ProgramReads, RunningProgram, Windowed, list, pick, running_programs};

fn window(pid: u32, path: &str, title: &str, area: u64) -> Windowed {
    Windowed { pid, path: path.to_owned(), title: title.to_owned(), area }
}

/// A desktop of fakes: the windows, the shell's process, our own folder, each pid's 3D running
/// time before and after the settle (`None`: no instance).
struct Fake {
    windows: Vec<Windowed>,
    shell: Option<u32>,
    times: Vec<(u32, Option<u64>, Option<u64>)>,
    settled: bool,
    reads: Vec<u32>,
}

impl ProgramReads for Fake {
    fn windows(&mut self) -> Vec<Windowed> {
        self.windows.clone()
    }

    fn shell(&mut self) -> Option<u32> {
        self.shell
    }

    fn own(&self, path: &str) -> bool {
        path.starts_with(r"C:\Backspin\")
    }

    fn three_d(&mut self, pid: u32) -> Option<u64> {
        self.reads.push(pid);
        let &(_, before, after) = self.times.iter().find(|(p, _, _)| *p == pid)?;
        if self.settled { after } else { before }
    }

    fn settle(&mut self) {
        self.settled = true;
    }
}

const GAME: &str = r"D:\Games\Fortnite\FortniteClient-Win64-Shipping.exe";
const VIEWER: &str = r"C:\Tools\viewer.exe";

/// Only processes whose 3D time advanced and that show a titled window are listed, the one that
/// drew the most first; the shell, our own programs, idle and windowless GPU users drop out.
#[test]
fn a_program_is_listed_when_its_3d_time_advances_and_it_shows_a_titled_window() {
    let mut fake = Fake {
        windows: vec![
            window(10, VIEWER, "Photos", 100),
            window(20, GAME, "Fortnite  ", 4_000),
            window(20, GAME, "", 9_000),
            window(30, r"C:\Windows\explorer.exe", "Program Manager", 8_000),
            window(40, r"C:\Backspin\Backspin.exe", "Backspin", 500),
            window(50, r"C:\Tools\notes.exe", "Notes", 300),
            window(60, r"C:\Tools\untitled.exe", "  ", 300),
        ],
        shell: Some(30),
        times: vec![
            (10, Some(100), Some(150)),
            (20, Some(1_000), Some(90_000)),
            (30, Some(0), Some(500)),
            (40, Some(0), Some(500)),
            (50, Some(70), Some(70)),
            (60, Some(0), Some(900)),
            // A browser's GPU process: it draws, but shows no window.
            (70, Some(0), Some(80_000)),
        ],
        settled: false,
        reads: Vec::new(),
    };
    let listed = list(&mut fake);
    let program = |path: &str, name: &str, three_d| RunningProgram {
        path: path.to_owned(),
        name: name.to_owned(),
        three_d,
    };
    assert_eq!(listed, [program(GAME, "Fortnite", 89_000), program(VIEWER, "Photos", 50)]);
    assert!(fake.settled);
    assert_eq!(fake.reads, [10, 20, 50, 10, 20, 50], "only titled, foreign windows are read");
}

/// Without any counter there is nothing to wait for: no settle, an empty list.
#[test]
fn without_counters_the_list_is_empty_and_nothing_waits() {
    let mut fake = Fake {
        windows: vec![window(20, GAME, "Fortnite", 4_000)],
        shell: None,
        times: Vec::new(),
        settled: false,
        reads: Vec::new(),
    };
    assert_eq!(list(&mut fake), []);
    assert!(!fake.settled);
}

/// Several processes of one program file are one row, the one that drew the most; the largest
/// titled window names it, the file stem when its title is blank; ties sort by name.
#[test]
fn one_row_per_program_file_named_by_its_largest_window_else_its_stem() {
    let windows = [
        window(1, GAME, "Fortnite small", 10),
        window(1, GAME, "Fortnite", 20),
        window(2, &GAME.to_lowercase(), "Fortnite launcher", 50),
        window(3, r"C:\Tools\b.exe", " ", 10),
        window(4, r"C:\Tools\a.exe", "Alpha", 10),
    ];
    let listed = pick(&windows, &[(1, 500), (2, 900), (3, 7), (4, 7), (9, 1_000)]);
    let names: Vec<&str> = listed.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Fortnite launcher", "Alpha", "b"]);
    assert_eq!(listed[0].three_d, 900);
}

/// The listing on this PC's desktop (rule `testing`, Platform FFI): it returns and prints its
/// cost without the settle and what it found. It reads only, opens no window.
#[test]
#[ignore = "gpu: reads the desktop's windows and every windowed process's GPU Engine counters"]
fn the_listing_on_this_desktop_returns_and_prints_its_cost() {
    let _watchdog = Watchdog::new("running programs", Duration::from_secs(30));
    let start = QpcClock.now();
    let listed = running_programs();
    let ms = QpcClock.now().since(start).as_hns() / 10_000;
    let settle = i64::try_from(super::SETTLE.as_millis()).unwrap();
    println!("listing took {ms} ms ({} ms without the settle)", ms - settle);
    for program in &listed {
        println!("{} ({} hns): {}", program.name, program.three_d, program.path);
    }
}

//! `ac-proof`: the anti-cheat proof of the game watcher and the evidence as a repeatable tool
//! (rule `anticheat`, AC-02, AC-03; the method is `docs/games.md`, Games without a profile).
//! Run it by hand after every change to `crates/bsp-capture/src/platform/`.
//!
//! `ac-proof --pid <pid> [--hwnd <hwnd>] [--probes <n>]` runs the product's own reads
//! (`bsp_capture::proof`) against the process `pid`, phase by phase: the name lookup, the
//! `GPU Engine` counters, Windows' game list, the input polls, the desktop scan, the focus poll,
//! the window facts and the cadence probe (`n` times, default 3). Without `--hwnd` the largest
//! shown window of the pid is the probe's.
//!
//! - **Counted three ways**, in this tool's own process: every system call by name with the
//!   process id `NtOpenProcess` asks for and the window `NtUserMessageCall` and
//!   `NtUserPostMessage` send to (`syscalls`); every handle opened and closed (the handle
//!   trace); the handle table after each phase, and sampled by a second thread as fast as it can
//!   while the phase runs again.
//! - **Two passes per phase.** The traced pass (calls, trace, table after) and the sampled pass
//!   are separate: the handle trace makes a use of a handle that another thread closed meanwhile
//!   raise `STATUS_INVALID_HANDLE` (0xC0000008), and the sampler queries handles the phase
//!   closes. With the sampler beside the trace, the probe aborted with exit 127 in the WGC phase
//!   in 3 of 8 runs; without it, in 0 of 8.
//! - **Fails** (exit 1) when a phase opens another process (`NtOpenProcess` to another pid),
//!   opens a thread of another process (`NtOpenThread`: the owner of the thread id its
//!   `CLIENT_ID` names, read while the thread lives), holds a handle to another process or one of
//!   its threads, or sends a message to a window that is not this process's. Before the phases,
//!   a control opens the target with `PROCESS_QUERY_LIMITED_INFORMATION`: the counter and the
//!   table must see it, else the proof is blind and exits 3. Exit 2 is a usage error.
//! - **Messages to the shell.** `SHQueryUserNotificationState` (the exclusive full-screen
//!   signal) asks the shell: one `NtUserMessageCall` to a window of the shell's process
//!   (`explorer.exe`, the owner of `GetShellWindow`) per call. Such a
//!   message is counted and printed as `shell`, not failed, unless the shell is the target; a
//!   window of any other process fails.

mod platform;

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io::Write;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

use bsp_capture::proof::{self, CounterRead, Counters, Polls, Scanner};

use crate::platform::syscalls::{self, Arg, Syscalls, Taken};
use crate::platform::win;

static SYSCALLS: OnceLock<Syscalls> = OnceLock::new();
/// The shell's process (module doc, Messages to the shell); 0 when it is the target.
static SHELL: OnceLock<u32> = OnceLock::new();

fn sys() -> &'static Syscalls {
    SYSCALLS.get().expect("installed first in main")
}

/// Writes one line to stdout; a closed stdout loses the report, not the verdict.
macro_rules! say {
    ($($arg:tt)*) => {{
        let _gone = writeln!(std::io::stdout().lock(), $($arg)*);
    }};
}

/// The target and the options.
struct Target {
    pid: u32,
    hwnd: Option<isize>,
    probes: u32,
}

fn parse(args: &[String]) -> Option<Target> {
    let number = |flag: &str| -> Option<i64> {
        let at = args.iter().position(|a| a == flag)?;
        let text = args.get(at + 1)?;
        match text.strip_prefix("0x") {
            Some(hex) => i64::from_str_radix(hex, 16).ok(),
            None => text.parse().ok(),
        }
    };
    let pid = u32::try_from(number("--pid")?).ok()?;
    let hwnd = number("--hwnd").and_then(|h| isize::try_from(h).ok());
    let probes = number("--probes").map_or(Some(3), |n| u32::try_from(n).ok())?;
    Some(Target { pid, hwnd, probes })
}

/// The object type names by type index, learned from the handles seen.
#[derive(Default)]
struct Types(BTreeMap<u32, String>);

impl Types {
    fn name(&mut self, handle: &win::Handle) -> String {
        if let Some(name) = self.0.get(&handle.kind) {
            return name.clone();
        }
        let name = win::type_name(handle.value);
        if !name.is_empty() {
            self.0.insert(handle.kind, name.clone());
        }
        name
    }
}

/// The process and thread handles in `table` that point at another process.
fn foreign(table: &[win::Handle], types: &mut Types) -> Vec<String> {
    let own = win::own_pid();
    let mut found = Vec::new();
    for handle in table {
        let kind = types.name(handle);
        let thread = match kind.as_str() {
            "Process" => false,
            "Thread" => true,
            _ => continue,
        };
        let pid = win::target_of(handle.value, thread);
        if pid != own && pid != 0 {
            found.push(format!("{kind} handle to pid {pid}, access {:#x}", handle.access));
        }
    }
    found
}

/// What one traced pass saw.
#[derive(Default)]
struct Traced {
    other_opens: Vec<u64>,
    own_opens: u64,
    /// `NtOpenThread` of a thread of this process.
    own_threads: u64,
    /// `NtOpenThread` of a thread of another process, or of one gone before it was resolved.
    other_threads: Vec<String>,
    own_messages: u64,
    shell_messages: u64,
    foreign_messages: Vec<String>,
    held: Vec<String>,
    opens: usize,
    closes: usize,
    watched: Vec<String>,
}

impl Traced {
    fn failures(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.other_opens.is_empty() {
            out.push(format!("NtOpenProcess to another pid {:?}", self.other_opens));
        }
        out.extend(self.other_threads.iter().map(|t| format!("NtOpenThread {t}")));
        out.extend(self.foreign_messages.iter().cloned());
        out.extend(self.held.iter().cloned());
        out
    }
}

/// The calls a reader wants to see named, when they occur.
const WATCHED: [&str; 12] = [
    "NtOpenProcess",
    "NtOpenThread",
    "NtDuplicateObject",
    "NtOpenProcessToken",
    "NtOpenProcessTokenEx",
    "NtGetNextProcess",
    "NtGetNextThread",
    "NtReadVirtualMemory",
    "NtWriteVirtualMemory",
    "NtUserSetWindowsHookEx",
    "NtUserSetWinEventHook",
    "NtUserSendInput",
];

fn judge(taken: &Taken, owners: &Owners, traced: &mut Traced) {
    let own = u64::from(win::own_pid());
    for (call, values) in &taken.args {
        for &value in values {
            match syscalls::arg_of(call) {
                Some(Arg::ProcessId) if value == own => traced.own_opens += 1,
                Some(Arg::ProcessId) => traced.other_opens.push(value),
                Some(Arg::ThreadId) => match owners
                    .threads
                    .get(&value)
                    .copied()
                    .unwrap_or_else(|| win::thread_owner(value))
                {
                    pid if u64::from(pid) == own => traced.own_threads += 1,
                    0 => traced.other_threads.push(format!("of thread {value}, gone")),
                    pid => traced.other_threads.push(format!("of thread {value} of pid {pid}")),
                },
                Some(Arg::Window) => {
                    match owners
                        .windows
                        .get(&value)
                        .copied()
                        .unwrap_or_else(|| win::window_pid(value))
                    {
                        pid if u64::from(pid) == own => traced.own_messages += 1,
                        pid if Some(&pid) == SHELL.get() && pid != 0 => traced.shell_messages += 1,
                        0 => traced
                            .foreign_messages
                            .push(format!("{call} to window {value:#x}, gone")),
                        pid => traced
                            .foreign_messages
                            .push(format!("{call} to window {value:#x} of pid {pid}")),
                    }
                }
                None => {}
            }
        }
    }
    let named = |name: &&str| taken.calls.get(*name).map(|n| format!("{name} x{n}"));
    traced.watched = WATCHED.iter().filter_map(named).collect();
    for call in ["NtUserMessageCall", "NtUserPostMessage"] {
        if let Some(n) = taken.calls.get(call) {
            traced.watched.push(format!("{call} x{n}"));
        }
    }
}

/// The owners the resolver read: of each window a message call names, and of each thread an
/// `NtOpenThread` names.
#[derive(Default)]
struct Owners {
    windows: BTreeMap<u64, u32>,
    threads: BTreeMap<u64, u32>,
}

/// The owner of every window a message call names and of every thread opened, read while it
/// lives (a window or a thread the phase's own code makes is gone when the phase ends), until
/// `stop`. It reads again every millisecond: a trampoline that woke it would make system calls of
/// its own (`syscalls`, How), the ones it counts.
#[expect(clippy::disallowed_methods, reason = "the resolver thread paces its reads")]
fn resolve_until(stop: &AtomicBool) -> Owners {
    let mut owners = Owners::default();
    loop {
        let done = stop.load(Ordering::Relaxed);
        for (call, values) in sys().peek() {
            let (map, owner): (_, fn(u64) -> u32) = match syscalls::arg_of(call) {
                Some(Arg::Window) => (&mut owners.windows, win::window_pid),
                Some(Arg::ThreadId) => (&mut owners.threads, win::thread_owner),
                _ => continue,
            };
            for value in values {
                if let Entry::Vacant(slot) = map.entry(value) {
                    let pid = owner(value);
                    if pid != 0 {
                        slot.insert(pid);
                    }
                }
            }
        }
        if done {
            return owners;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The traced pass of `work` (module doc, Two passes).
fn traced(work: &mut dyn FnMut(), types: &mut Types) -> Traced {
    let tracing = win::trace_begin();
    sys().mark();
    let stop = AtomicBool::new(false);
    let owners = std::thread::scope(|scope| {
        let resolver = scope.spawn(|| resolve_until(&stop));
        work();
        stop.store(true, Ordering::Relaxed);
        resolver.join().unwrap_or_default()
    });
    let taken = sys().take();
    let (opens, closes) = if tracing { win::trace_end() } else { (0, 0) };
    let mut traced = Traced { opens, closes, ..Traced::default() };
    judge(&taken, &owners, &mut traced);
    traced.held = foreign(&win::handles(), types);
    traced
}

/// The sampled pass of `work`: table snapshots taken while it runs, and the handles to another
/// process among the handles that were not in the table before. The work starts once the sampler
/// has taken its first snapshot.
fn sampled(work: &mut dyn FnMut()) -> (u32, Vec<String>) {
    let before = win::handles();
    let stop = AtomicBool::new(false);
    let (first, ready) = mpsc::channel();
    std::thread::scope(|scope| {
        let stop = &stop;
        let sampler = scope.spawn(move || {
            let mut types = Types::default();
            let (mut rounds, mut found) = (0_u32, Vec::new());
            while !stop.load(Ordering::Relaxed) {
                rounds += 1;
                let new: Vec<win::Handle> =
                    win::handles().into_iter().filter(|h| !before.contains(h)).collect();
                for line in foreign(&new, &mut types) {
                    if !found.contains(&line) {
                        found.push(line);
                    }
                }
                if rounds == 1 {
                    // The main thread waits for exactly this message.
                    let _main_gone = first.send(());
                }
            }
            (rounds, found)
        });
        // It fails only when the sampler panicked, which its join reports.
        let _snapshot = ready.recv();
        work();
        stop.store(true, Ordering::Relaxed);
        sampler.join().unwrap_or_default()
    })
}

/// Runs one phase in both passes, prints it and returns its failures.
fn phase(name: &str, work: &mut dyn FnMut(), types: &mut Types) -> Vec<String> {
    let seen = traced(work, types);
    let (rounds, sampled_foreign) = sampled(work);
    let mut failures = seen.failures();
    failures.extend(sampled_foreign.iter().map(|line| format!("sampled: {line}")));
    say!(
        "phase {name}: NtOpenProcess other {} own {}, NtOpenThread other {} own {}, messages own {} shell {} foreign {}, \
         handles to another process {} (traced) {} (sampled, {rounds} snapshots); \
         handle events {} opens {} closes; {}",
        seen.other_opens.len(),
        seen.own_opens,
        seen.other_threads.len(),
        seen.own_threads,
        seen.own_messages,
        seen.shell_messages,
        seen.foreign_messages.len(),
        seen.held.len(),
        sampled_foreign.len(),
        seen.opens,
        seen.closes,
        if failures.is_empty() { "ok" } else { "FAIL" }
    );
    if !seen.watched.is_empty() {
        say!("  calls: {}", seen.watched.join(", "));
    }
    let mut counted: BTreeMap<&str, u32> = BTreeMap::new();
    for line in &failures {
        *counted.entry(line).or_default() += 1;
    }
    for (line, times) in counted {
        say!("  FAIL: {line} (x{times})");
    }
    failures
}

/// The control (module doc, Fails): one limited open of the target, held while the table is
/// read. True when the counter and the table both saw it.
fn control(pid: u32, types: &mut Types) -> bool {
    sys().mark();
    let handle = win::control_open(pid);
    let taken = sys().take();
    let held = foreign(&win::handles(), types);
    win::close(handle);
    let mut seen = Traced::default();
    judge(&taken, &Owners::default(), &mut seen);
    let counted = seen.other_opens.contains(&u64::from(pid));
    let tabled = handle == 0 || held.iter().any(|h| h.contains(&format!("pid {pid}")));
    say!(
        "control limited open of the target: counter {}, table {}{}",
        if counted { "saw it" } else { "MISSED it" },
        if tabled { "saw it" } else { "MISSED it" },
        if handle == 0 { " (the open was refused)" } else { "" }
    );
    counted && tabled
}

/// The largest shown window of `pid`, else any window of it.
fn window_of(pid: u32) -> Option<isize> {
    let windows = Scanner::default().scan();
    let own = windows.iter().filter(|w| w.pid == pid);
    let shown = own.clone().filter(|w| !w.minimized).max_by_key(|w| w.area);
    shown.or_else(|| own.max_by_key(|w| w.area)).map(|w| w.hwnd)
}

fn describe(read: CounterRead) -> String {
    match read {
        CounterRead::Times { three_d, decode } => format!("3D {three_d}, decode {decode}"),
        CounterRead::NoInstance => "no instance".to_owned(),
        CounterRead::Unavailable => "unavailable".to_owned(),
    }
}

/// One phase: its name and its work.
type Phase = (String, Box<dyn FnMut()>);

/// The phases on the target's window `hwnd`: its facts and `probes` cadence probes.
fn window_phases(hwnd: isize, probes: u32, list: &mut Vec<Phase>) {
    list.push((
        "window facts x20 (style, menu, shell window)".to_owned(),
        Box::new(move || {
            let mut polls = Polls::default();
            for _ in 0..20 {
                let _facts = polls.front(hwnd);
            }
        }),
    ));
    list.push((
        "title x20".to_owned(),
        Box::new(move || {
            let mut polls = Polls::default();
            for _ in 0..20 {
                let _title = polls.title(hwnd);
            }
        }),
    ));
    list.push((
        "exclusive full screen x20 (SHQueryUserNotificationState)".to_owned(),
        Box::new(move || {
            let mut polls = Polls::default();
            for _ in 0..20 {
                let _exclusive = polls.exclusive(hwnd);
            }
        }),
    ));
    list.push((
        format!("cadence probe x{probes}"),
        Box::new(move || {
            for _ in 0..probes {
                let buckets = proof::probe(hwnd);
                say!("  probe: {buckets:?}");
            }
        }),
    ));
}

/// The phases against `target` (module doc), each with its work.
fn phases(target: &Target, path: &str) -> Vec<Phase> {
    let pid = target.pid;
    let mut list: Vec<Phase> = vec![
        (
            "name lookup".to_owned(),
            Box::new(move || {
                let _path = proof::image_path(pid);
            }),
        ),
        (
            "counters, one evaluation (open, 5 reads, close)".to_owned(),
            Box::new(move || {
                let mut counters = Counters::default();
                for _ in 0..5 {
                    let _read = counters.read(pid);
                }
                counters.close(pid);
            }),
        ),
        (
            "counters, 2000 reads".to_owned(),
            Box::new(move || {
                let mut counters = Counters::default();
                for _ in 0..2000 {
                    let _read = counters.read(pid);
                }
            }),
        ),
    ];
    let path = path.to_owned();
    list.push((
        "registry hint".to_owned(),
        Box::new(move || {
            let _hinted = Polls::default().known_to_windows(&path);
        }),
    ));
    list.push((
        "input polls x100".to_owned(),
        Box::new(|| {
            let mut polls = Polls::default();
            for _ in 0..100 {
                let _input = polls.input();
            }
        }),
    ));
    list.push((
        "desktop scan x20 (names of every window's process)".to_owned(),
        Box::new(|| {
            let mut scanner = Scanner::default();
            for _ in 0..20 {
                let _windows = scanner.scan();
            }
        }),
    ));
    list.push((
        "focus poll x100".to_owned(),
        Box::new(|| {
            for _ in 0..100 {
                let _front = proof::foreground_process();
            }
        }),
    ));
    if let Some(hwnd) = target.hwnd {
        window_phases(hwnd, target.probes, &mut list);
    }
    list
}

/// The run's first lines: the counter, the target and its counters now.
fn header(sys: &Syscalls, target: &Target, path: &str) {
    say!(
        "ac-proof: {} system call stubs counted; own pid {}, target pid {} ({}), window {}",
        sys.stubs(),
        win::own_pid(),
        target.pid,
        path.rsplit('\\').next().unwrap_or_default(),
        target.hwnd.map_or_else(
            || "none (probe and window facts skipped)".to_owned(),
            |h| format!("{h:#x}")
        )
    );
    say!("  counters of the target: {}", describe(Counters::default().read(target.pid)));
}

fn main() -> ExitCode {
    let sys = SYSCALLS.get_or_init(Syscalls::install);
    let args: Vec<String> = std::env::args().collect();
    let Some(mut target) = parse(&args) else {
        say!("usage: ac-proof --pid <pid> [--hwnd <hwnd>] [--probes <n>]");
        return ExitCode::from(2);
    };
    target.hwnd = target.hwnd.or_else(|| window_of(target.pid));
    let path = proof::image_path(target.pid).unwrap_or_default();
    header(sys, &target, &path);
    let shell = win::shell_pid();
    let _set = SHELL.set(if shell == target.pid { 0 } else { shell });
    let mut types = Types::default();
    if !control(target.pid, &mut types) {
        say!("ac-proof: BLIND (the control was not seen)");
        return ExitCode::from(3);
    }
    let mut failed = 0;
    for (name, mut work) in phases(&target, &path) {
        if !phase(&name, work.as_mut(), &mut types).is_empty() {
            failed += 1;
        }
    }
    if failed == 0 {
        say!("ac-proof: PASS");
        ExitCode::SUCCESS
    } else {
        say!("ac-proof: FAIL in {failed} phase(s)");
        ExitCode::from(1)
    }
}

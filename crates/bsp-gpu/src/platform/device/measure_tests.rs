//! How long a thread waits for the device while one below normal works with it and a third keeps
//! the processor busy: `cargo test --release -p bsp-gpu --lib asked_for -- --ignored --nocapture`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, NORMAL_PRIORITY_CLASS, SetPriorityClass,
    SetThreadAffinityMask, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};

use crate::platform::display::software_device;

/// The processor all three share.
const SHARED: usize = 1 << 5;
const RUN: Duration = Duration::from_secs(20);
/// What the one below normal does with the device each time, about a decoded picture's worth.
const WORK: Duration = Duration::from_micros(500);

fn stay_on_the_shared_one() {
    // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: changes the calling thread's processors only.
    assert_ne!(unsafe { SetThreadAffinityMask(thread, SHARED) }, 0, "one processor");
}

#[test]
#[ignore = "measure: twenty seconds of one full processor"]
#[expect(clippy::disallowed_methods, reason = "a measurement reads the clock and waits")]
fn the_device_asked_for_while_a_thread_below_normal_works_with_it() {
    // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: changes this process's class only: none of the machine's other work is in between.
    unsafe { SetPriorityClass(process, NORMAL_PRIORITY_CLASS) }.unwrap();
    let (device, over) = (software_device().unwrap(), AtomicBool::new(false));
    let spin = |time: Duration| {
        let begun = Instant::now();
        while begun.elapsed() < time {
            std::hint::spin_loop();
        }
    };
    let mut waited = thread::scope(|scope| {
        scope.spawn(|| {
            stay_on_the_shared_one();
            while !over.load(Ordering::Relaxed) {
                std::hint::spin_loop();
            }
        });
        scope.spawn(|| {
            stay_on_the_shared_one();
            // SAFETY: as in `stay_on_the_shared_one`.
            let thread = unsafe { GetCurrentThread() };
            // SAFETY: changes the calling thread's priority only.
            unsafe { SetThreadPriority(thread, THREAD_PRIORITY_BELOW_NORMAL) }.unwrap();
            while !over.load(Ordering::Relaxed) {
                let held = device.hold();
                spin(WORK);
                drop(held);
                spin(10 * WORK);
            }
        });
        let asks = scope.spawn(|| {
            stay_on_the_shared_one();
            let (begun, mut waited) = (Instant::now(), Vec::new());
            while begun.elapsed() < RUN {
                thread::sleep(Duration::from_millis(6));
                let asked = Instant::now();
                drop(device.hold());
                waited.push(asked.elapsed());
            }
            over.store(true, Ordering::Relaxed);
            waited
        });
        asks.join().unwrap()
    });
    waited.sort_unstable();
    let late: Vec<Duration> =
        waited.iter().copied().filter(|wait| wait.as_millis() >= 10).collect();
    let (count, all, worst) = (late.len(), late.iter().sum::<Duration>(), waited.last().unwrap());
    let asked = waited.len();
    println!("asked {asked} times, {count} waited 10 ms or more, {all:?} in all, worst {worst:?}");
}

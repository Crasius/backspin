//! What the tests of other parts count on when their calls come from several threads.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::{Call, FakeTarget};
use crate::target::{RemoteRef, Target as _};

/// Regression: two parts that were sent in the same moment both found what another PC does there, and the one
/// that came second to take it panicked; the move it was part of never ended.
#[test]
fn what_another_pc_does_happens_once_among_calls_side_by_side() {
    const TIMES: u32 = 20_000;
    let (target, happened) = (FakeTarget::new(), Arc::new(AtomicU32::new(0)));
    target.put_object("clip", b"clip");
    let ask = || drop(target.stat(&RemoteRef::named("clip".to_owned())).unwrap());
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| (0..TIMES).for_each(|_| ask()));
        }
        for _ in 0..TIMES {
            let happened = Arc::clone(&happened);
            target.meanwhile(Call::Stat, move |_target| {
                happened.fetch_add(1, Ordering::Relaxed);
            });
        }
    });
    // Those that came after the last of them had asked.
    (0..TIMES).for_each(|_| ask());
    assert_eq!(happened.load(Ordering::Relaxed), TIMES);
}

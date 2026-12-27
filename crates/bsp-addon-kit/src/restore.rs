//! What the add-ons share that bring the clips of their storage back into a library that lost them
//! (`bsp_store::library::add_remote`): many small reads side by side, and the name a clip had there.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::threads::lower_thread_priority;

/// Sidecars and pictures read at once (our own).
const LANES: usize = 8;

/// `name` without its folder and extension.
pub fn stem_of(name: &str) -> &str {
    let file = name.rsplit('/').next().unwrap_or(name);
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

/// `work` on each of `items` on up to [`LANES`] threads below normal priority; the results in the
/// items' order.
pub fn in_lanes<'a, T: Sync, R: Send>(items: &'a [T], work: impl Fn(&'a T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|scope| {
        for _ in 0..LANES.min(items.len()) {
            scope.spawn(|| {
                if let Err(error) = lower_thread_priority() {
                    tracing::debug!("a reading thread keeps its priority: {error}");
                }
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(at) else { return };
                    let result = work(item);
                    done.lock().unwrap_or_else(PoisonError::into_inner).push((at, result));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lanes_keep_the_order_and_a_stem_is_the_name_alone() {
        let items: Vec<usize> = (0..100).collect();
        assert_eq!(
            in_lanes(&items, |item| item * 2),
            items.iter().map(|i| i * 2).collect::<Vec<_>>()
        );
        assert_eq!(in_lanes(&[0_usize; 0], |item| *item), [0_usize; 0]);
        assert_eq!(stem_of("Game/a.v2.mp4"), "a.v2");
    }
}

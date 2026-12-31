//! Test support shared by the workspace's tests (rule `testing`).
//!
//! - [`CountingAllocator`] and [`count_allocations`]: the allocation-free steady-state tests of
//!   RS-ENG-02. A test binary installs the allocator with `#[global_allocator]`; it never ships.
//! - [`pattern`]: the pattern window of the end-to-end check (rule `testing`, End to end), its
//!   counter code and the test device.
//! - [`cpu`]: busy CPU load pinned to chosen processors and the recorder's process placement,
//!   for the end-to-end check under load (rule `pipeline`, PL-07).
//! - [`gpu`]: a game-like GPU load that counts its own frame rate and frame times, and a
//!   process's GPU running time and submissions, for the end-to-end check next to a GPU load
//!   (rule `pipeline`, PL-07), and the process's dedicated GPU memory.
//! - [`killed`]: a program that dies in the middle of its work.

pub mod cpu;
pub mod gpu;
pub mod killed;
pub mod pattern;
mod platform;

pub use platform::counting_alloc::{CountingAllocator, count_allocations, count_held};

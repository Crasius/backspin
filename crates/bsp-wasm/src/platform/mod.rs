//! What needs `unsafe`: a file of machine code, and the processor time of a thread.

mod load;
#[cfg(windows)]
mod time;

pub use load::load;
#[cfg(windows)]
pub use time::thread_time;

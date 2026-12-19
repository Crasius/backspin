//! What runs behind the views: background work, the asynchronous values views show, the memory
//! and disk caches (their policy is the table in the crate docs). The toasts' model is
//! `ui_theme::toasts`.

mod background;
mod cold;
mod load;
mod memory;

pub use background::{Background, EXIT_WAIT, Spawner, Task, TaskPoll, WORKER_THREADS};
pub use cold::{COLD_BUDGET_BYTES, ColdTier, MAGIC as COLD_MAGIC};
pub use load::{LOST, Live, Load, Publisher};
pub use memory::{
    BoundedCache, Holder, TextureMemory, UNSEEN_TEXTURE_SECONDS, holders, texture_bytes,
};

//! What the pages say of this PC's drives, read on a background worker: whether the replay buffer
//! may stay on the SSD ([`drive`]), the space the clips have ([`free`]) and what lies in the
//! Exports folder ([`export_folder`]).

pub mod drive;
pub mod export_folder;
pub mod free;

//! This binary as a worker: started with a job file it does that one job and ends, and nothing of
//! the recorder starts. The app starts it for an export ([`export`]), the add-on host for what an
//! add-on makes of clips ([`media`]).

pub mod export;
pub mod media;

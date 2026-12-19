//! The tool's Windows calls, each behind a safe function (RS-DONT-03): the system call counter
//! (`syscalls`) and the reads of this tool's own process with the two controls (`win`).

pub mod syscalls;
pub mod win;

//! The engine's own Win32 calls (RS-DONT-03): in tests, the detector's synthetic frame surface.
//! The local UTC offset for clip names and the daily budget is `bsp_model::time`'s. Everything else the engine touches of
//! Windows goes through the crates it wires: the free space of the clips volume for the disk
//! health check is `bsp_store::free_space`, the one wrapper of `GetDiskFreeSpaceExW`.

#[cfg(test)]
pub(crate) mod surface;

pub(crate) use bsp_model::time::utc_offset_minutes;
pub(crate) use bsp_store::free_space;

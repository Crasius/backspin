//! The names of oneVPL's status codes (`mfxStatus` in `mfxdefs.h`), for errors and logs. A code
//! the vendored header does not name reads as `MFX_STATUS_UNKNOWN`.

use super::vpl_sys::Status;
use crate::BackendStatus;

/// Every `mfxStatus` of the header with its name; the layout test checks each value.
pub const STATUS_NAMES: [(Status, &str); 35] = [
    (0, "MFX_ERR_NONE"),
    (-1, "MFX_ERR_UNKNOWN"),
    (-2, "MFX_ERR_NULL_PTR"),
    (-3, "MFX_ERR_UNSUPPORTED"),
    (-4, "MFX_ERR_MEMORY_ALLOC"),
    (-5, "MFX_ERR_NOT_ENOUGH_BUFFER"),
    (-6, "MFX_ERR_INVALID_HANDLE"),
    (-7, "MFX_ERR_LOCK_MEMORY"),
    (-8, "MFX_ERR_NOT_INITIALIZED"),
    (-9, "MFX_ERR_NOT_FOUND"),
    (-10, "MFX_ERR_MORE_DATA"),
    (-11, "MFX_ERR_MORE_SURFACE"),
    (-12, "MFX_ERR_ABORTED"),
    (-13, "MFX_ERR_DEVICE_LOST"),
    (-14, "MFX_ERR_INCOMPATIBLE_VIDEO_PARAM"),
    (-15, "MFX_ERR_INVALID_VIDEO_PARAM"),
    (-16, "MFX_ERR_UNDEFINED_BEHAVIOR"),
    (-17, "MFX_ERR_DEVICE_FAILED"),
    (-18, "MFX_ERR_MORE_BITSTREAM"),
    (-21, "MFX_ERR_GPU_HANG"),
    (-22, "MFX_ERR_REALLOC_SURFACE"),
    (-23, "MFX_ERR_RESOURCE_MAPPED"),
    (-24, "MFX_ERR_NOT_IMPLEMENTED"),
    (-25, "MFX_ERR_MORE_EXTBUFFER"),
    (1, "MFX_WRN_IN_EXECUTION"),
    (2, "MFX_WRN_DEVICE_BUSY"),
    (3, "MFX_WRN_VIDEO_PARAM_CHANGED"),
    (4, "MFX_WRN_PARTIAL_ACCELERATION"),
    (5, "MFX_WRN_INCOMPATIBLE_VIDEO_PARAM"),
    (6, "MFX_WRN_VALUE_NOT_CHANGED"),
    (7, "MFX_WRN_OUT_OF_RANGE"),
    (10, "MFX_WRN_FILTER_SKIPPED"),
    (12, "MFX_ERR_NONE_PARTIAL_OUTPUT"),
    (13, "MFX_WRN_ALLOC_TIMEOUT_EXPIRED"),
    (-10000, "MFX_ERR_MORE_DATA_SUBMIT_TASK"),
];

/// `status` with its header name.
pub fn named(status: Status) -> BackendStatus {
    let name = STATUS_NAMES
        .iter()
        .find(|(code, _)| *code == status)
        .map_or("MFX_STATUS_UNKNOWN", |(_, name)| name);
    BackendStatus { code: i64::from(status), name }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_reads_with_its_header_name() {
        assert_eq!(named(-15).to_string(), "MFX_ERR_INVALID_VIDEO_PARAM (-15)");
        assert_eq!(named(2).name, "MFX_WRN_DEVICE_BUSY");
        assert_eq!(named(-99).name, "MFX_STATUS_UNKNOWN");
    }
}

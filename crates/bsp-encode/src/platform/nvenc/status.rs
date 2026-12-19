//! `NVENCSTATUS` values as the shared [`BackendStatus`], with the header's names.

use crate::error::BackendStatus;

/// The `NVENCSTATUS` names in the order of their values (the enum counts up from 0); the layout
/// test checks each value against the header.
pub(super) const STATUS_NAMES: [&str; 27] = [
    "NV_ENC_SUCCESS",
    "NV_ENC_ERR_NO_ENCODE_DEVICE",
    "NV_ENC_ERR_UNSUPPORTED_DEVICE",
    "NV_ENC_ERR_INVALID_ENCODERDEVICE",
    "NV_ENC_ERR_INVALID_DEVICE",
    "NV_ENC_ERR_DEVICE_NOT_EXIST",
    "NV_ENC_ERR_INVALID_PTR",
    "NV_ENC_ERR_INVALID_EVENT",
    "NV_ENC_ERR_INVALID_PARAM",
    "NV_ENC_ERR_INVALID_CALL",
    "NV_ENC_ERR_OUT_OF_MEMORY",
    "NV_ENC_ERR_ENCODER_NOT_INITIALIZED",
    "NV_ENC_ERR_UNSUPPORTED_PARAM",
    "NV_ENC_ERR_LOCK_BUSY",
    "NV_ENC_ERR_NOT_ENOUGH_BUFFER",
    "NV_ENC_ERR_INVALID_VERSION",
    "NV_ENC_ERR_MAP_FAILED",
    "NV_ENC_ERR_NEED_MORE_INPUT",
    "NV_ENC_ERR_ENCODER_BUSY",
    "NV_ENC_ERR_EVENT_NOT_REGISTERD",
    "NV_ENC_ERR_GENERIC",
    "NV_ENC_ERR_INCOMPATIBLE_CLIENT_KEY",
    "NV_ENC_ERR_UNIMPLEMENTED",
    "NV_ENC_ERR_RESOURCE_REGISTER_FAILED",
    "NV_ENC_ERR_RESOURCE_NOT_REGISTERED",
    "NV_ENC_ERR_RESOURCE_NOT_MAPPED",
    "NV_ENC_ERR_NEED_MORE_OUTPUT",
];

/// An `NVENCSTATUS` with its header name; codes newer than the header read `NV_ENC_ERR_UNKNOWN`.
pub(super) fn named(code: u32) -> BackendStatus {
    let name = usize::try_from(code)
        .ok()
        .and_then(|index| STATUS_NAMES.get(index))
        .copied()
        .unwrap_or("NV_ENC_ERR_UNKNOWN");
    BackendStatus { code: i64::from(code), name }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The table's values are checked against the header by the layout test.
    #[test]
    fn codes_newer_than_the_header_read_unknown_without_panicking() {
        assert_eq!(named(27).to_string(), "NV_ENC_ERR_UNKNOWN (27)");
        assert_eq!(named(u32::MAX).name, "NV_ENC_ERR_UNKNOWN");
        assert_eq!(named(8).to_string(), "NV_ENC_ERR_INVALID_PARAM (8)");
    }
}

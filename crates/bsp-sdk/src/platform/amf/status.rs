//! `AMF_RESULT` values as the shared [`BackendStatus`], with the header's names.

use crate::BackendStatus;

/// The `AMF_RESULT` names in the order of their values (the enum counts up from `AMF_OK` = 0);
/// the layout test checks each value against the header.
pub const STATUS_NAMES: [&str; 46] = [
    "AMF_OK",
    "AMF_FAIL",
    "AMF_UNEXPECTED",
    "AMF_ACCESS_DENIED",
    "AMF_INVALID_ARG",
    "AMF_OUT_OF_RANGE",
    "AMF_OUT_OF_MEMORY",
    "AMF_INVALID_POINTER",
    "AMF_NO_INTERFACE",
    "AMF_NOT_IMPLEMENTED",
    "AMF_NOT_SUPPORTED",
    "AMF_NOT_FOUND",
    "AMF_ALREADY_INITIALIZED",
    "AMF_NOT_INITIALIZED",
    "AMF_INVALID_FORMAT",
    "AMF_WRONG_STATE",
    "AMF_FILE_NOT_OPEN",
    "AMF_NO_DEVICE",
    "AMF_DIRECTX_FAILED",
    "AMF_OPENCL_FAILED",
    "AMF_GLX_FAILED",
    "AMF_XV_FAILED",
    "AMF_ALSA_FAILED",
    "AMF_EOF",
    "AMF_REPEAT",
    "AMF_INPUT_FULL",
    "AMF_RESOLUTION_CHANGED",
    "AMF_RESOLUTION_UPDATED",
    "AMF_INVALID_DATA_TYPE",
    "AMF_INVALID_RESOLUTION",
    "AMF_CODEC_NOT_SUPPORTED",
    "AMF_SURFACE_FORMAT_NOT_SUPPORTED",
    "AMF_SURFACE_MUST_BE_SHARED",
    "AMF_DECODER_NOT_PRESENT",
    "AMF_DECODER_SURFACE_ALLOCATION_FAILED",
    "AMF_DECODER_NO_FREE_SURFACES",
    "AMF_ENCODER_NOT_PRESENT",
    "AMF_DEM_ERROR",
    "AMF_DEM_PROPERTY_READONLY",
    "AMF_DEM_REMOTE_DISPLAY_CREATE_FAILED",
    "AMF_DEM_START_ENCODING_FAILED",
    "AMF_DEM_QUERY_OUTPUT_FAILED",
    "AMF_TAN_CLIPPING_WAS_REQUIRED",
    "AMF_TAN_UNSUPPORTED_VERSION",
    "AMF_NEED_MORE_INPUT",
    "AMF_VULKAN_FAILED",
];

/// An `AMF_RESULT` with its header name; codes newer than the header read `AMF_UNKNOWN`.
pub fn named(code: i32) -> BackendStatus {
    let name = usize::try_from(code)
        .ok()
        .and_then(|index| STATUS_NAMES.get(index))
        .copied()
        .unwrap_or("AMF_UNKNOWN");
    BackendStatus { code: i64::from(code), name }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The table's values are checked against the header by the layout test.
    #[test]
    fn codes_outside_the_header_read_unknown_without_panicking() {
        assert_eq!(named(46).to_string(), "AMF_UNKNOWN (46)");
        assert_eq!(named(-1).name, "AMF_UNKNOWN");
        assert_eq!(named(30).to_string(), "AMF_CODEC_NOT_SUPPORTED (30)");
    }
}

//! The one error type of the crate. A D3D11 or DXGI failure keeps the name of the call and the
//! `HRESULT` it returned, so the engine's health state (PL-09) can name what failed.

use bsp_model::units::FrameSize;

/// What went wrong on the GPU side.
#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    /// A D3D11, DXGI or compiler call returned a failure `HRESULT`.
    #[error("{call} failed: {source}")]
    Call {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    /// A call succeeded but left its out parameter empty, which its contract rules out.
    #[error("{0} succeeded without returning its object")]
    Missing(&'static str),
    #[error("no adapter has the LUID {0:#018x}")]
    AdapterNotFound(u64),
    /// The chosen adapter is a software rasteriser (Microsoft Basic Render Driver).
    #[error("adapter '{0}' is a software adapter")]
    SoftwareAdapter(String),
    /// Feature level `11_0` is the minimum for `cs_5_0` compute shaders and typed UAV stores.
    #[error("the device offers feature level {0:#x}, 11_0 is the minimum")]
    FeatureLevel(i32),
    #[error("format {format} lacks {missing}")]
    FormatUnsupported { format: &'static str, missing: &'static str },
    #[error("shader {name} failed to compile: {log}")]
    ShaderCompile { name: &'static str, log: String },
    /// A call this build does not serve (a conversion into another format than the converter's).
    #[error("not supported yet: {0}")]
    Unsupported(&'static str),
    #[error("frame size {size} is invalid: {why}")]
    InvalidSize { size: FrameSize, why: &'static str },
    #[error("texture is {actual}, expected {expected}")]
    SizeMismatch { expected: FrameSize, actual: FrameSize },
    /// A surface to copy has another DXGI format than the pool's textures.
    #[error("surface format {actual} does not match the pool format {expected}")]
    FormatMismatch { expected: i32, actual: i32 },
    #[error("region setup is invalid: {0}")]
    InvalidRegions(&'static str),
    /// The masks passed to `RegionStats::poll` do not have the shape of the regions.
    #[error("the masks do not match the regions' grids and classes")]
    MaskShape,
    #[error("pool capacity {0} is outside 1 to 32")]
    PoolCapacity(usize),
}

/// Names the call of a failed `windows` result.
pub(crate) trait CallContext<T> {
    fn context(self, call: &'static str) -> Result<T, GpuError>;
}

impl<T> CallContext<T> for windows::core::Result<T> {
    fn context(self, call: &'static str) -> Result<T, GpuError> {
        self.map_err(|source| GpuError::Call { call, source })
    }
}

/// The object a create call returned through its out parameter.
pub(crate) fn created<T>(call: &'static str, out: Option<T>) -> Result<T, GpuError> {
    out.ok_or(GpuError::Missing(call))
}

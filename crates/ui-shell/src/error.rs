//! What can go wrong between the interface and the screen. A failed Direct3D or DXGI call keeps its
//! name and the `HRESULT` it returned.

/// Why a picture could not be drawn.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DrawError {
    /// A Direct3D, DXGI or `DirectComposition` call returned a failure `HRESULT`.
    #[error("{call} failed: {source}")]
    Call {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    /// A call succeeded but left its out parameter empty, which its contract rules out.
    #[error("{0} succeeded without returning its object")]
    Missing(&'static str),
    /// More of something than Direct3D counts.
    #[error("{0} is more than one draw takes")]
    TooMuch(&'static str),
}

/// Names the call of a failed `windows` result.
pub(crate) trait CallContext<T> {
    fn context(self, call: &'static str) -> Result<T, DrawError>;
}

impl<T> CallContext<T> for windows::core::Result<T> {
    fn context(self, call: &'static str) -> Result<T, DrawError> {
        self.map_err(|source| DrawError::Call { call, source })
    }
}

/// The object a create call returned through its out parameter.
pub(crate) fn created<T>(call: &'static str, out: Option<T>) -> Result<T, DrawError> {
    out.ok_or(DrawError::Missing(call))
}

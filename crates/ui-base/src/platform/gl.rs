//! The OpenGL driver's own strings, for the frame stats overlay: which GPU (or software rasterizer)
//! draws the UI.
#![expect(unsafe_code, reason = "glow's string queries are unsafe GL calls")]

use eframe::glow::{self, HasContext as _};

/// What draws the UI.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Renderer {
    /// "OpenGL" plus the driver's version string.
    pub api: String,
    /// `GL_RENDERER`: the GPU or software rasterizer.
    pub device: String,
    pub vendor: String,
    pub is_software: bool,
}

/// The renderer behind `gl`, eframe's context (`CreationContext::gl`).
pub fn renderer(gl: &glow::Context) -> Renderer {
    // SAFETY: eframe hands out the context current on the UI thread; GL_VERSION is a valid
    // string parameter.
    let version = unsafe { gl.get_parameter_string(glow::VERSION) };
    // SAFETY: as above, for GL_RENDERER.
    let device = unsafe { gl.get_parameter_string(glow::RENDERER) };
    // SAFETY: as above, for GL_VENDOR.
    let vendor = unsafe { gl.get_parameter_string(glow::VENDOR) };
    Renderer { api: format!("OpenGL {version}"), is_software: is_software(&device), device, vendor }
}

/// Microsoft's GDI fallback and basic render driver, Mesa's `llvmpipe`/`softpipe` and `SwiftShader`
/// draw on the CPU.
pub fn is_software(device: &str) -> bool {
    let device = device.to_ascii_lowercase();
    ["gdi generic", "llvmpipe", "softpipe", "swiftshader", "basic render"]
        .iter()
        .any(|software| device.contains(software))
}

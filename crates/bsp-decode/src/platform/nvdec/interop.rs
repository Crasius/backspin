//! A GPU frame into the player's GL textures, on the UI thread inside a paint callback.
//!
//! - **Tier 1, zero copy:** the luma (`R8`/`R16`) and chroma (`RG8`/`RG16`) textures, or the
//!   three plane textures of a 4:4:4 frame, are
//!   registered with CUDA (`cuGraphicsGLRegisterImage`, write-discard); an upload maps them, copies
//!   the frame's planes into their arrays on the GPU and unmaps them. The unmap orders the copy
//!   before the GL work that follows \[docs: CUDA driver API, Graphics Interoperability\]. Nothing
//!   crosses the bus.
//! - **Tier 2, through the host:** when the GL context runs on another GPU than the decoder's
//!   device, or a registration fails, the planes come down into one pinned host buffer
//!   (`cuMemHostAlloc`) and go up with `glTexSubImage2D` (the player's upload of a frame in host memory).
//! - **Which device:** `cuGLGetDevices` names the CUDA devices of the current GL context; when
//!   the decoder's device (the adapter that records) is not among them, tier 2 serves.
//! - **Log:** the tier and `GL_RENDERER` go to the log once per run.
//! - **Lifetime:** registrations and the host buffer belong to the context; [`Interop::destroy`]
//!   frees them before the renderer deletes its textures (UM-02).

use std::ffi::c_void;
use std::sync::{Arc, Once};

use super::context::{Context, CudaError, Current, check};
use super::cuda_sys::{
    CU_GL_DEVICE_LIST_ALL, CU_GRAPHICS_REGISTER_FLAGS_WRITE_DISCARD, CU_MEMORYTYPE_ARRAY,
    CU_MEMORYTYPE_DEVICE, CU_MEMORYTYPE_HOST, CuArray, CuGraphicsResource, CudaMemcpy2d,
};
use super::frame::{GpuFrame, MAX_PLANES};
use crate::error::DecodeError;

/// `GL_TEXTURE_2D`.
const GL_TEXTURE_2D: u32 = 0x0DE1;
/// The CUDA devices `cuGLGetDevices` may name. Our bound: more GPUs behind one GL context do not
/// occur on a desktop.
const GL_DEVICES: usize = 4;

/// How frames reach the textures (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    ZeroCopy,
    Host,
}

/// The GL names of the textures a frame's planes go to, in the planes' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Textures {
    pub names: [u32; MAX_PLANES],
    /// How many of `names` count: the planes of the frames.
    pub count: usize,
}

type Resources = [CuGraphicsResource; MAX_PLANES];

/// The interop state of one renderer (module doc).
pub struct Interop {
    context: Arc<Context>,
    tier: Tier,
    /// The registered textures (tier 1); the resources past their count are null.
    registered: Option<(Textures, Resources)>,
    /// The pinned host buffer and its size (tier 2).
    host: Option<(*mut c_void, usize)>,
}

// SAFETY: the handles are driver objects any thread may use with the context current; the
// renderer that owns the interop uses it only inside paint callbacks on the UI thread.
unsafe impl Send for Interop {}

impl Interop {
    /// The interop for frames like `frame` (of its CUDA context); the GL context must be
    /// current.
    pub fn new(frame: &GpuFrame, gl_renderer: &str) -> Self {
        let context = frame.context();
        let tier = match gl_devices(context) {
            Ok(devices) if devices.contains(&context.device()) => Tier::ZeroCopy,
            Ok(_) => Tier::Host,
            Err(error) => {
                tracing::warn!(%error, "decode: GL devices unknown, frames go through the host");
                Tier::Host
            }
        };
        let interop = Self { context: Arc::clone(context), tier, registered: None, host: None };
        interop.log(gl_renderer);
        interop
    }

    fn log(&self, gl_renderer: &str) {
        static LOGGED: Once = Once::new();
        LOGGED.call_once(|| {
            tracing::info!(tier = ?self.tier, gl_renderer, device = self.context.device(), "decode: GPU frames reach GL");
        });
    }

    pub fn tier(&self) -> Tier {
        self.tier
    }

    /// Whether `frame` can use this interop: it lies on the same device.
    pub fn serves(&self, frame: &GpuFrame) -> bool {
        let context = frame.context();
        Arc::ptr_eq(&self.context, context) || self.context.device() == context.device()
    }

    /// Registers `textures` unless they are registered already; falls back to tier 2 when CUDA
    /// refuses them. The GL context must be current.
    pub fn register(&mut self, textures: Textures) {
        if self.tier != Tier::ZeroCopy
            || self.registered.is_some_and(|(names, _)| names == textures)
        {
            return;
        }
        let context = Arc::clone(&self.context);
        let result = context.current().and_then(|current| {
            self.unregister(&current);
            let mut resources: Resources = [std::ptr::null_mut(); MAX_PLANES];
            let names = textures.names.into_iter().take(textures.count);
            for (resource, texture) in resources.iter_mut().zip(names) {
                // SAFETY: `texture` is a live 2D texture of the current GL context with its
                // storage allocated; the pointer is a live local. Unregistered in `unregister`.
                let status = unsafe {
                    (current.api().graphics_gl_register_image)(
                        resource,
                        texture,
                        GL_TEXTURE_2D,
                        CU_GRAPHICS_REGISTER_FLAGS_WRITE_DISCARD,
                    )
                };
                if let Err(error) = check("cuGraphicsGLRegisterImage", status) {
                    self.registered = Some((textures, resources));
                    self.unregister(&current);
                    return Err(error);
                }
            }
            self.registered = Some((textures, resources));
            Ok(())
        });
        if let Err(error) = result {
            tracing::warn!(%error, "decode: GL textures not registered, frames go through the host");
            self.tier = Tier::Host;
        }
    }

    /// Lets go of the registered textures before the renderer gives them new storage; the next
    /// [`Interop::register`] registers them again.
    pub fn forget_textures(&mut self) {
        if self.registered.is_none() {
            return;
        }
        let context = Arc::clone(&self.context);
        match context.current() {
            Ok(current) => self.unregister(&current),
            Err(error) => tracing::warn!(%error, "decode: GL textures not unregistered"),
        }
    }

    fn unregister(&mut self, current: &Current<'_>) {
        let Some((_, resources)) = self.registered.take() else {
            return;
        };
        for resource in resources.into_iter().filter(|resource| !resource.is_null()) {
            // SAFETY: a resource registered in `register`, unregistered once.
            let status = unsafe { (current.api().graphics_unregister_resource)(resource) };
            if let Err(error) = check("cuGraphicsUnregisterResource", status) {
                tracing::warn!(%error, "decode: GL texture not unregistered");
            }
        }
    }

    /// Copies `frame` into the registered textures (tier 1).
    pub fn copy_to_textures(&mut self, frame: &GpuFrame) -> Result<(), DecodeError> {
        self.copy_mapped_frame(frame).map_err(super::failed)
    }

    fn copy_mapped_frame(&mut self, frame: &GpuFrame) -> Result<(), CudaError> {
        let Some((textures, mut resources)) = self.registered else {
            return Err(CudaError {
                call: "cuGraphicsMapResources (no registered textures)",
                code: 0,
            });
        };
        let current = self.context.current()?;
        let api = current.api();
        let count = u32::try_from(textures.count).unwrap_or(0);
        // SAFETY: the first `count` resources are registered in this context; the stream is the
        // default one.
        let status = unsafe {
            (api.graphics_map_resources)(count, resources.as_mut_ptr(), std::ptr::null_mut())
        };
        check("cuGraphicsMapResources", status)?;
        let copied = copy_mapped(&current, frame, &resources[..textures.count]);
        // SAFETY: the resources mapped above, unmapped once.
        let status = unsafe {
            (api.graphics_unmap_resources)(count, resources.as_mut_ptr(), std::ptr::null_mut())
        };
        copied?;
        check("cuGraphicsUnmapResources", status)
    }

    /// Copies `frame` into the pinned host buffer (tier 2): every plane's rows in order,
    /// without padding.
    pub fn copy_to_host(&mut self, frame: &GpuFrame) -> Result<&[u8], DecodeError> {
        self.copy_down(frame).map_err(super::failed)
    }

    fn copy_down(&mut self, frame: &GpuFrame) -> Result<&[u8], CudaError> {
        let bytes = frame.layout().packed_len();
        let context = Arc::clone(&self.context);
        let current = context.current()?;
        let buffer = match self.host {
            Some((buffer, size)) if size >= bytes => buffer,
            _ => {
                self.free_host(&current);
                let mut buffer = std::ptr::null_mut();
                // SAFETY: the pointer is a live local; freed once in `free_host`.
                let status = unsafe { (current.api().mem_host_alloc)(&raw mut buffer, bytes, 0) };
                check("cuMemHostAlloc", status)?;
                self.host = Some((buffer, bytes));
                buffer
            }
        };
        let mut offset = 0;
        for plane in frame.planes() {
            let copy = CudaMemcpy2d {
                src_memory_type: CU_MEMORYTYPE_DEVICE,
                src_device: plane.pointer,
                src_pitch: frame.pitch(),
                dst_memory_type: CU_MEMORYTYPE_HOST,
                dst_host: buffer.cast::<u8>().wrapping_add(offset).cast(),
                dst_pitch: plane.row,
                width_in_bytes: plane.row,
                height: plane.rows,
                ..CudaMemcpy2d::empty()
            };
            // SAFETY: the source lies in the frame's buffer, the destination in the pinned buffer
            // of at least `bytes`; a copy to host memory returns once it is done.
            let status = unsafe { (current.api().memcpy_2d)(&raw const copy) };
            check("cuMemcpy2D", status)?;
            offset += plane.row * plane.rows;
        }
        drop(current);
        // SAFETY: the buffer holds `bytes` initialised bytes (written above) and lives until the
        // next call or `destroy`, which both need `&mut self`.
        Ok(unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), bytes) })
    }

    fn free_host(&mut self, current: &Current<'_>) {
        if let Some((buffer, _)) = self.host.take() {
            // SAFETY: the buffer from `cuMemHostAlloc`, freed once.
            let status = unsafe { (current.api().mem_free_host)(buffer) };
            if let Err(error) = check("cuMemFreeHost", status) {
                tracing::warn!(%error, "decode: pinned buffer not freed");
            }
        }
    }

    /// Frees the registrations and the host buffer; call before the textures are deleted.
    pub fn destroy(mut self) {
        let context = Arc::clone(&self.context);
        match context.current() {
            Ok(current) => {
                self.unregister(&current);
                self.free_host(&current);
            }
            Err(error) => tracing::warn!(%error, "decode: GL interop not freed"),
        }
    }
}

/// The CUDA devices of the current GL context.
fn gl_devices(context: &Context) -> Result<Vec<i32>, CudaError> {
    let current = context.current()?;
    let mut devices = [0_i32; GL_DEVICES];
    let mut count = 0_u32;
    let capacity = u32::try_from(GL_DEVICES).unwrap_or(1);
    // SAFETY: the pointers are live locals with room for `capacity` devices; a GL context is
    // current (the caller's contract).
    let status = unsafe {
        (current.api().gl_get_devices)(
            &raw mut count,
            devices.as_mut_ptr(),
            capacity,
            CU_GL_DEVICE_LIST_ALL,
        )
    };
    check("cuGLGetDevices", status)?;
    let count = usize::try_from(count).unwrap_or(0).min(GL_DEVICES);
    Ok(devices[..count].to_vec())
}

/// Copies the frame's planes into the mapped textures' arrays, a plane per resource.
fn copy_mapped(
    current: &Current<'_>,
    frame: &GpuFrame,
    resources: &[CuGraphicsResource],
) -> Result<(), CudaError> {
    for (&resource, plane) in resources.iter().zip(frame.planes()) {
        let mut array: CuArray = std::ptr::null_mut();
        // SAFETY: `resource` is mapped; the pointer is a live local.
        let status = unsafe {
            (current.api().graphics_sub_resource_get_mapped_array)(&raw mut array, resource, 0, 0)
        };
        check("cuGraphicsSubResourceGetMappedArray", status)?;
        let copy = CudaMemcpy2d {
            src_memory_type: CU_MEMORYTYPE_DEVICE,
            src_device: plane.pointer,
            src_pitch: frame.pitch(),
            dst_memory_type: CU_MEMORYTYPE_ARRAY,
            dst_array: array,
            width_in_bytes: plane.row,
            height: plane.rows,
            ..CudaMemcpy2d::empty()
        };
        // SAFETY: the source lies in the frame's buffer; the array is the texture's storage, which
        // the renderer allocated at the plane's size and format.
        let status = unsafe { (current.api().memcpy_2d)(&raw const copy) };
        check("cuMemcpy2D", status)?;
    }
    Ok(())
}

//! The decoder's owned AMF objects: each wrapper holds one reference and gives it back on drop,
//! as bsp-sdk's `object` module does for the encoder's; a context and a component are terminated
//! first. Every method is one vtable call of `super::sys`; the caller names the call in its error.
//!
//! The factory and the loaded runtime are bsp-sdk's ([`AmfLibrary`]); every object made here must
//! not outlive it (the field order of `super::runtime::Runtime`).
#![expect(
    unsafe_code,
    reason = "AMF's C interface; each block is one documented call inside a safe wrapper"
)]

use std::ffi::c_void;
use std::ptr::NonNull;

use bsp_sdk::amf::amf_sys::{
    self as sdk, AMF_DX11_0, AMF_MEMORY_HOST, AMF_OK, AmfResult, AmfVariant,
};
use bsp_sdk::amf::library::AmfLibrary;
use bsp_sdk::amf::object::checked;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::core::{Interface as _, PCWSTR};

use super::sys::{
    Buffer, BufferVtbl, Caps, CapsVtbl, Component, ComponentVtbl, Context, ContextVtbl, Data,
    DataVtbl, IID_AMF_SURFACE, IoCaps, IoCapsVtbl, Plane, PlaneVtbl, Surface, SurfaceVtbl,
};

/// An AMF object as the headers lay it out: a pointer to its vtable and nothing else.
trait Object {
    type Vtbl: 'static;
}

macro_rules! objects {
    ($($object:ty => $vtbl:ty),* $(,)?) => {
        $(impl Object for $object {
            type Vtbl = $vtbl;
        })*
    };
}

objects!(
    Context => ContextVtbl,
    Component => ComponentVtbl,
    Caps => CapsVtbl,
    IoCaps => IoCapsVtbl,
    Data => DataVtbl,
    Buffer => BufferVtbl,
    Surface => SurfaceVtbl,
    Plane => PlaneVtbl,
);

/// The vtable of `object`.
///
/// # Safety
///
/// `object` points at a live AMF object of type `O`.
unsafe fn vtable<'a, O: Object>(object: *mut O) -> &'a O::Vtbl {
    // SAFETY: a live AMF object starts with its vtable pointer (the caller's promise).
    let vtbl = unsafe { object.cast::<*const O::Vtbl>().read() };
    // SAFETY: a live object's vtable lives as long as the runtime.
    unsafe { &*vtbl }
}

/// An owned AMF object: the pointer and its one reference.
macro_rules! owned {
    ($($(#[$doc:meta])* $name:ident($object:ty);)*) => {
        $(
            $(#[$doc])*
            pub(super) struct $name(NonNull<$object>);

            impl $name {
                fn ptr(&self) -> *mut $object {
                    self.0.as_ptr()
                }

                fn vtbl(&self) -> &<$object as Object>::Vtbl {
                    // SAFETY: the wrapper holds a live object.
                    unsafe { vtable(self.ptr()) }
                }
            }
        )*
    };
}

owned! {
    /// An AMF context on the adapter's D3D11 device.
    DecodeContext(Context);
    /// One decoder component.
    DecodeComponent(Component);
    /// A component's capabilities.
    DecodeCaps(Caps);
    /// The input or output side of the capabilities.
    SideCaps(IoCaps);
    /// One sample's bytes, to submit.
    Input(Buffer);
    /// What `QueryOutput` handed out.
    Output(Data);
    /// A decoded picture.
    Picture(Surface);
}

/// The status as `Err` unless it is `AMF_OK`, with an object from the out pointer.
fn made<O, W>(status: AmfResult, raw: *mut O, wrap: fn(NonNull<O>) -> W) -> Result<W, AmfResult> {
    checked(status)?;
    NonNull::new(raw).map(wrap).ok_or(status)
}

/// The vtable of `library`'s factory.
fn factory_vtbl(library: &AmfLibrary) -> &sdk::FactoryVtbl {
    // SAFETY: the factory is live while `library` is (it has no reference count).
    let factory = unsafe { &*library.factory() };
    // SAFETY: a live factory's vtable lives as long as the runtime.
    unsafe { &*factory.vtbl }
}

impl DecodeContext {
    /// A context of `library`'s factory, initialised on `device` (`InitDX11`); the call that
    /// failed is named with its status.
    pub(super) fn on(
        library: &AmfLibrary,
        device: &ID3D11Device,
    ) -> Result<Self, (&'static str, AmfResult)> {
        let factory = library.factory();
        let vtbl = factory_vtbl(library);
        let mut raw: *mut sdk::Context = std::ptr::null_mut();
        // SAFETY: a live factory and a valid out pointer.
        let status = unsafe { (vtbl.create_context)(factory, &raw mut raw) };
        let context = made(status, raw.cast::<Context>(), Self)
            .map_err(|status| ("AMFFactory::CreateContext", status))?;
        // SAFETY: a live context and a live D3D11 device, which the context keeps a reference to.
        let status =
            unsafe { (context.vtbl().init_dx11)(context.ptr(), device.as_raw(), AMF_DX11_0) };
        checked(status).map_err(|status| ("AMFContext::InitDX11", status))?;
        Ok(context)
    }

    /// A component of `library`'s factory on this context, `id` one of `sys`' decoder names.
    pub(super) fn component(
        &self,
        library: &AmfLibrary,
        id: PCWSTR,
    ) -> Result<DecodeComponent, AmfResult> {
        let factory = library.factory();
        let vtbl = factory_vtbl(library);
        let mut raw: *mut sdk::Component = std::ptr::null_mut();
        // SAFETY: a live factory and context (the same object bsp-sdk's `Context` names), a
        // NUL-terminated id and a valid out pointer.
        let status = unsafe {
            (vtbl.create_component)(
                factory,
                self.ptr().cast::<sdk::Context>(),
                id.as_ptr(),
                &raw mut raw,
            )
        };
        made(status, raw.cast::<Component>(), DecodeComponent)
    }

    /// A buffer in host memory holding `bytes`, whose frame comes out with `pts`.
    pub(super) fn input(&self, bytes: &[u8], pts: i64) -> Result<Input, AmfResult> {
        let mut raw: *mut Buffer = std::ptr::null_mut();
        // SAFETY: a live context and a valid out pointer.
        let status = unsafe {
            (self.vtbl().alloc_buffer)(self.ptr(), AMF_MEMORY_HOST, bytes.len(), &raw mut raw)
        };
        let input = made(status, raw, Input)?;
        let vtbl = input.vtbl();
        // SAFETY: a live buffer.
        let native = unsafe { (vtbl.get_native)(input.ptr()) }.cast::<u8>();
        // SAFETY: a live buffer.
        let size = unsafe { (vtbl.get_size)(input.ptr()) };
        if native.is_null() || size < bytes.len() {
            return Err(sdk::AMF_NOT_SUPPORTED);
        }
        // SAFETY: the buffer's host memory holds `size` >= `bytes.len()` bytes, which nothing
        // else reads or writes before the submit.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), native, bytes.len()) };
        // SAFETY: a live buffer.
        unsafe { (vtbl.set_pts)(input.ptr(), pts) };
        Ok(input)
    }
}

impl Drop for DecodeContext {
    fn drop(&mut self) {
        // SAFETY: the context is live; `Terminate` ends its work. Its result and the count
        // change nothing at teardown.
        let _ended = unsafe { (self.vtbl().terminate)(self.ptr()) };
        // SAFETY: gives back this wrapper's one reference after the context's work ended.
        let _count = unsafe { (self.vtbl().release)(self.ptr()) };
    }
}

impl DecodeComponent {
    pub(super) fn set(&self, name: PCWSTR, value: AmfVariant) -> Result<(), AmfResult> {
        // SAFETY: a live component, a NUL-terminated name and a number or flag by value.
        checked(unsafe { (self.vtbl().set_property)(self.ptr(), name.as_ptr(), value) })
    }

    pub(super) fn init(&self, format: i32, width: i32, height: i32) -> AmfResult {
        // SAFETY: a live component; the sizes are the stream's, checked against the caps.
        unsafe { (self.vtbl().init)(self.ptr(), format, width, height) }
    }

    pub(super) fn caps(&self) -> Result<DecodeCaps, AmfResult> {
        let mut raw: *mut Caps = std::ptr::null_mut();
        // SAFETY: a live component and a valid out pointer.
        let status = unsafe { (self.vtbl().get_caps)(self.ptr(), &raw mut raw) };
        made(status, raw, DecodeCaps)
    }

    /// `SubmitInput` of `input`, or of nothing to go on with the last one after `AMF_REPEAT`.
    pub(super) fn submit(&self, input: Option<&Input>) -> AmfResult {
        let data = input.map_or(std::ptr::null_mut(), |input| input.ptr().cast::<Data>());
        // SAFETY: a live component and a live buffer, which is an `AMFData` (its vtable starts
        // with `AMFData`'s), or null as the decode guide says after `AMF_REPEAT`; the component
        // takes its own reference.
        unsafe { (self.vtbl().submit_input)(self.ptr(), data) }
    }

    /// `QueryOutput`: the status and, with `AMF_OK`, what came out.
    pub(super) fn query(&self) -> (AmfResult, Option<Output>) {
        let mut raw: *mut Data = std::ptr::null_mut();
        // SAFETY: a live component and a valid out pointer; a returned object carries one
        // reference, which `Output` gives back.
        let status = unsafe { (self.vtbl().query_output)(self.ptr(), &raw mut raw) };
        (status, NonNull::new(raw).map(Output))
    }

    pub(super) fn drain(&self) -> AmfResult {
        // SAFETY: a live component.
        unsafe { (self.vtbl().drain)(self.ptr()) }
    }

    pub(super) fn flush(&self) -> AmfResult {
        // SAFETY: a live component.
        unsafe { (self.vtbl().flush)(self.ptr()) }
    }
}

impl Drop for DecodeComponent {
    fn drop(&mut self) {
        // SAFETY: a live component; `Terminate` ends its work, as the context's drop.
        let _ended = unsafe { (self.vtbl().terminate)(self.ptr()) };
        // SAFETY: gives back this wrapper's one reference after the component's work ended.
        let _count = unsafe { (self.vtbl().release)(self.ptr()) };
    }
}

impl DecodeCaps {
    /// `AMF_ACCELERATION_TYPE`: hardware, GPU compute, software or not supported.
    pub(super) fn acceleration(&self) -> i32 {
        // SAFETY: a live object.
        unsafe { (self.vtbl().get_acceleration_type)(self.ptr()) }
    }

    pub(super) fn input(&self) -> Result<SideCaps, AmfResult> {
        let mut raw: *mut IoCaps = std::ptr::null_mut();
        // SAFETY: a live object and a valid out pointer.
        let status = unsafe { (self.vtbl().get_input_caps)(self.ptr(), &raw mut raw) };
        made(status, raw, SideCaps)
    }

    pub(super) fn output(&self) -> Result<SideCaps, AmfResult> {
        let mut raw: *mut IoCaps = std::ptr::null_mut();
        // SAFETY: a live object and a valid out pointer.
        let status = unsafe { (self.vtbl().get_output_caps)(self.ptr(), &raw mut raw) };
        made(status, raw, SideCaps)
    }
}

impl SideCaps {
    /// The smallest and the largest width, then height.
    pub(super) fn sizes(&self) -> ([i32; 2], [i32; 2]) {
        let (mut width, mut height) = ([0; 2], [0; 2]);
        let vtbl = self.vtbl();
        // SAFETY: a live object and two valid out pointers.
        unsafe { (vtbl.get_width_range)(self.ptr(), &raw mut width[0], &raw mut width[1]) };
        // SAFETY: a live object and two valid out pointers.
        unsafe { (vtbl.get_height_range)(self.ptr(), &raw mut height[0], &raw mut height[1]) };
        (width, height)
    }

    /// The surface formats listed.
    pub(super) fn formats(&self) -> Vec<i32> {
        // SAFETY: a live object.
        let count = unsafe { (self.vtbl().get_num_of_formats)(self.ptr()) };
        (0..count)
            .filter_map(|index| {
                let (mut format, mut native) = (0_i32, 0_u8);
                // SAFETY: a live object, an index below the count and two valid out pointers.
                let status = unsafe {
                    (self.vtbl().get_format_at)(self.ptr(), index, &raw mut format, &raw mut native)
                };
                (status == AMF_OK).then_some(format)
            })
            .collect()
    }
}

impl Output {
    /// The output as the picture it is (`QueryInterface` for `AMFSurface`).
    pub(super) fn picture(&self) -> Result<Picture, AmfResult> {
        let mut raw: *mut c_void = std::ptr::null_mut();
        // SAFETY: a live object, the header's interface id and a valid out pointer; a returned
        // surface carries one reference of its own.
        let status =
            unsafe { (self.vtbl().query_interface)(self.ptr(), &IID_AMF_SURFACE, &raw mut raw) };
        made(status, raw.cast::<Surface>(), Picture)
    }
}

/// One plane of a [`Picture`] in host memory, borrowed from it.
pub(super) struct PlaneView<'a> {
    pub bytes: &'a [u8],
    /// Bytes per row.
    pub pitch: usize,
    /// Where the picture starts, in samples and rows.
    pub offset: (usize, usize),
    /// Samples per row and rows.
    pub size: (usize, usize),
    /// Bytes per sample (two for NV12's interleaved chroma).
    pub sample: usize,
}

impl Picture {
    /// The pts its sample was submitted with (`AMF_TS_DECODE`).
    pub(super) fn pts(&self) -> i64 {
        // SAFETY: a live surface.
        unsafe { (self.vtbl().get_pts)(self.ptr()) }
    }

    /// `AMF_SURFACE_FORMAT`.
    pub(super) fn format(&self) -> i32 {
        // SAFETY: a live surface.
        unsafe { (self.vtbl().get_format)(self.ptr()) }
    }

    /// `AMF_MEMORY_TYPE` the picture lies in now.
    pub(super) fn memory(&self) -> i32 {
        // SAFETY: a live surface.
        unsafe { (self.vtbl().get_memory_type)(self.ptr()) }
    }

    /// Moves the picture into host memory in place (`Convert(AMF_MEMORY_HOST)`).
    pub(super) fn to_host(&self) -> Result<(), AmfResult> {
        // SAFETY: a live surface that only this wrapper holds.
        checked(unsafe { (self.vtbl().convert)(self.ptr(), AMF_MEMORY_HOST) })
    }

    /// The planes in host memory; call after [`Picture::to_host`]. `None` when a plane has no
    /// memory or a size the runtime gave makes no sense.
    pub(super) fn planes(&self) -> Option<Vec<PlaneView<'_>>> {
        // SAFETY: a live surface.
        let count = unsafe { (self.vtbl().get_planes_count)(self.ptr()) };
        (0..count).map(|index| self.plane(index)).collect()
    }

    fn plane(&self, index: usize) -> Option<PlaneView<'_>> {
        // SAFETY: a live surface and an index below its plane count; the plane is the
        // surface's and lives while it does.
        let plane = unsafe { (self.vtbl().get_plane_at)(self.ptr(), index) };
        if plane.is_null() {
            return None;
        }
        // SAFETY: a live plane of a live surface.
        let vtbl = unsafe { vtable(plane) };
        let int = |get: unsafe extern "system" fn(*mut Plane) -> i32| {
            // SAFETY: a live plane; each getter only reads.
            usize::try_from(unsafe { get(plane) }).ok()
        };
        let pitch = int(vtbl.get_h_pitch)?;
        let offset = (int(vtbl.get_offset_x)?, int(vtbl.get_offset_y)?);
        let size = (int(vtbl.get_width)?, int(vtbl.get_height)?);
        let sample = int(vtbl.get_pixel_size_in_bytes)?;
        let rows = offset.1.checked_add(size.1)?;
        let length = pitch.checked_mul(rows)?;
        // SAFETY: a live plane in host memory.
        let native = unsafe { (vtbl.get_native)(plane) }.cast::<u8>();
        if native.is_null() || offset.0.checked_add(size.0)?.checked_mul(sample)? > pitch {
            return None;
        }
        // SAFETY: a host plane holds `pitch` bytes for each of its rows from the top, offset
        // rows included; it lives while the surface does, which the borrow ties the slice to.
        let bytes = unsafe { std::slice::from_raw_parts(native, length) };
        Some(PlaneView { bytes, pitch, offset, size, sample })
    }
}

macro_rules! released {
    ($($name:ident),* $(,)?) => {
        $(impl Drop for $name {
            fn drop(&mut self) {
                // SAFETY: gives back this wrapper's one reference.
                let _count = unsafe { (self.vtbl().release)(self.ptr()) };
            }
        })*
    };
}

released!(DecodeCaps, SideCaps, Input, Output, Picture);

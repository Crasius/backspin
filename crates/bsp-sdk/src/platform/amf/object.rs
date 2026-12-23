//! Owned AMF objects: each wrapper holds one reference to its object and gives it back on drop
//! (`amf_sys`, Reference counts), so no path leaks one and none is released twice. The calls are
//! thin: a wrapper method is one vtable call, and the caller turns its `AmfResult` into an error
//! with the call's name (`bsp-encode`'s setup and encoder).
//!
//! - A context and a component are also terminated on drop: `Terminate` ends their work on the
//!   GPU before the last reference goes.
//! - [`Variant`] owns what `GetProperty` filled: an interface value holds a reference, which the
//!   variant gives back. The properties bsp-encode reads are numbers, flags and buffers; a string
//!   value, which the runtime allocates with its own heap, is never asked for.

use std::ffi::c_void;
use std::ptr::NonNull;

use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::core::{Interface as _, PCWSTR};

use super::amf_sys::{
    AMF_DX11_0, AMF_MEMORY_CPU_DEFAULT, AMF_MEMORY_HOST, AMF_OK, AMF_SURFACE_GRAY32,
    AMF_SURFACE_USAGE_DEFAULT, AMF_SURFACE_USAGE_LINEAR, AMF_VARIANT_BOOL, AMF_VARIANT_INT64,
    AMF_VARIANT_INTERFACE, AmfResult, AmfVariant, Buffer, BufferVtbl, Caps, CapsVtbl, Component,
    ComponentVtbl, Context, Context1, Context1Vtbl, ContextVtbl, Data, DataVtbl, Factory,
    FactoryVtbl, IID_AMF_BUFFER, IID_AMF_CONTEXT1, Interface, InterfaceVtbl, IoCaps, IoCapsVtbl,
    Plane, PlaneVtbl, Surface, SurfaceVtbl,
};
use super::library::AmfLibrary;

/// An AMF object as the headers lay it out: a pointer to its vtable and nothing else
/// (`amf_sys`).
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
    Interface => InterfaceVtbl,
    Factory => FactoryVtbl,
    Context => ContextVtbl,
    Context1 => Context1Vtbl,
    Component => ComponentVtbl,
    Caps => CapsVtbl,
    IoCaps => IoCapsVtbl,
    Surface => SurfaceVtbl,
    Plane => PlaneVtbl,
    Data => DataVtbl,
    Buffer => BufferVtbl,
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

/// `Ok` for `AMF_OK`, the status otherwise.
pub fn checked(status: AmfResult) -> Result<(), AmfResult> {
    if status == AMF_OK { Ok(()) } else { Err(status) }
}

/// An AMF context on a D3D11 device.
pub struct AmfContext(NonNull<Context>);

impl AmfContext {
    /// A context of `library`'s factory, initialised on `device` (`InitDX11`). The call that
    /// failed is named with its status.
    pub fn on(
        library: &AmfLibrary,
        device: &ID3D11Device,
    ) -> Result<Self, (&'static str, AmfResult)> {
        let factory = library.factory();
        let mut raw: *mut Context = std::ptr::null_mut();
        // SAFETY: the factory is live while `library` is.
        let vtbl = unsafe { vtable(factory) };
        // SAFETY: a live factory; the out pointer is a valid local.
        let status = unsafe { (vtbl.create_context)(factory, &raw mut raw) };
        checked(status).map_err(|s| ("AMFFactory::CreateContext", s))?;
        let context = Self(NonNull::new(raw).ok_or(("AMFFactory::CreateContext", status))?);
        // SAFETY: a live context and a live D3D11 device, which the context keeps a reference
        // to; AMF_DX11_0 is the lowest feature level it asks for.
        let status =
            unsafe { (context.vtbl().init_dx11)(context.ptr(), device.as_raw(), AMF_DX11_0) };
        checked(status).map_err(|s| ("AMFContext::InitDX11", s))?;
        Ok(context)
    }

    fn ptr(&self) -> *mut Context {
        self.0.as_ptr()
    }

    fn vtbl(&self) -> &ContextVtbl {
        // SAFETY: the wrapper holds a live object.
        unsafe { vtable(self.ptr()) }
    }

    /// A component of `library`'s factory on this context, `id` one of `props`' component names.
    pub fn component(&self, library: &AmfLibrary, id: PCWSTR) -> Result<AmfComponent, AmfResult> {
        let factory = library.factory();
        let mut raw: *mut Component = std::ptr::null_mut();
        // SAFETY: the factory is live while `library` is.
        let vtbl = unsafe { vtable(factory) };
        // SAFETY: a live factory and context, a NUL-terminated id and a valid out pointer.
        let status =
            unsafe { (vtbl.create_component)(factory, self.ptr(), id.as_ptr(), &raw mut raw) };
        checked(status)?;
        NonNull::new(raw).map(AmfComponent).ok_or(status)
    }

    /// A surface over `texture`, read in place (`CreateSurfaceFromDX11Native`).
    pub fn wrap(&self, texture: &ID3D11Texture2D) -> Result<AmfSurface, AmfResult> {
        let mut raw: *mut Surface = std::ptr::null_mut();
        // SAFETY: a live context and a live texture of its device; no observer.
        let status = unsafe {
            (self.vtbl().create_surface_from_dx11_native)(
                self.ptr(),
                texture.as_raw(),
                &raw mut raw,
                std::ptr::null_mut(),
            )
        };
        checked(status)?;
        NonNull::new(raw).map(AmfSurface).ok_or(status)
    }

    /// A surface in host memory of `format` and `width` x `height` (`AllocSurface`).
    pub fn host_surface(
        &self,
        format: i32,
        width: i32,
        height: i32,
    ) -> Result<AmfSurface, AmfResult> {
        let mut raw: *mut Surface = std::ptr::null_mut();
        // SAFETY: a live context and a valid out pointer.
        let status = unsafe {
            (self.vtbl().alloc_surface)(
                self.ptr(),
                AMF_MEMORY_HOST,
                format,
                width,
                height,
                &raw mut raw,
            )
        };
        checked(status)?;
        NonNull::new(raw).map(AmfSurface).ok_or(status)
    }

    /// A region map: a linear GRAY32 surface in host memory of `width` x `height` entries
    /// (`AMFContext1::AllocSurfaceEx`, with the flags of AMD's `SimpleROI` sample).
    pub fn region_map(&self, width: i32, height: i32) -> Result<AmfSurface, AmfResult> {
        let mut context: *mut c_void = std::ptr::null_mut();
        // SAFETY: a live context, the header's interface id and a valid out pointer.
        let status = unsafe {
            (self.vtbl().query_interface)(self.ptr(), &IID_AMF_CONTEXT1, &raw mut context)
        };
        checked(status)?;
        let context = NonNull::new(context.cast::<Context1>()).ok_or(status)?.as_ptr();
        // SAFETY: the query handed out a live `AMFContext1`.
        let vtbl = unsafe { vtable(context) };
        let mut raw: *mut Surface = std::ptr::null_mut();
        // SAFETY: a live context and a valid out pointer.
        let status = unsafe {
            (vtbl.alloc_surface_ex)(
                context,
                AMF_MEMORY_HOST,
                AMF_SURFACE_GRAY32,
                width,
                height,
                AMF_SURFACE_USAGE_DEFAULT | AMF_SURFACE_USAGE_LINEAR,
                AMF_MEMORY_CPU_DEFAULT,
                &raw mut raw,
            )
        };
        // SAFETY: gives back the query's one reference; this wrapper still holds its own.
        let _count = unsafe { (vtbl.release)(context) };
        checked(status)?;
        NonNull::new(raw).map(AmfSurface).ok_or(status)
    }
}

impl Drop for AmfContext {
    fn drop(&mut self) {
        // SAFETY: the context is live; `Terminate` ends its work. Its result and the count
        // change nothing at teardown.
        let _ended = unsafe { (self.vtbl().terminate)(self.ptr()) };
        // SAFETY: gives back this wrapper's one reference after the context's work ended.
        let _count = unsafe { (self.vtbl().release)(self.ptr()) };
    }
}

/// An AMF component: one encoder.
pub struct AmfComponent(NonNull<Component>);

impl AmfComponent {
    fn ptr(&self) -> *mut Component {
        self.0.as_ptr()
    }

    fn vtbl(&self) -> &ComponentVtbl {
        // SAFETY: the wrapper holds a live object.
        unsafe { vtable(self.ptr()) }
    }

    pub fn set(&self, name: PCWSTR, value: AmfVariant) -> Result<(), AmfResult> {
        // SAFETY: a live component, a NUL-terminated name and a variant by value; an interface
        // value is not owned by the variant (`AmfVariant::interface`).
        checked(unsafe { (self.vtbl().set_property)(self.ptr(), name.as_ptr(), value) })
    }

    pub fn get(&self, name: PCWSTR) -> Result<Variant, AmfResult> {
        let mut value = Variant(AmfVariant::empty());
        // SAFETY: a live component, a NUL-terminated name and a variant to fill, which then owns
        // what the runtime put in it.
        checked(unsafe {
            (self.vtbl().get_property)(self.ptr(), name.as_ptr(), &raw mut value.0)
        })?;
        Ok(value)
    }

    pub fn init(&self, format: i32, width: i32, height: i32) -> Result<(), AmfResult> {
        // SAFETY: a live component; the sizes are the config's, checked against the caps.
        checked(unsafe { (self.vtbl().init)(self.ptr(), format, width, height) })
    }

    /// `SubmitInput` of `surface`; the status as it is, `AMF_INPUT_FULL` included.
    pub fn submit(&self, surface: &AmfSurface) -> AmfResult {
        // SAFETY: a live component and a live surface, which is an `AMFData` (`AMFSurface`
        // extends it, so its vtable starts with `AMFData`'s); the component takes its own
        // reference.
        unsafe { (self.vtbl().submit_input)(self.ptr(), surface.ptr().cast::<Data>()) }
    }

    /// `QueryOutput`: the status and, with `AMF_OK`, the packet.
    pub fn query(&self) -> (AmfResult, Option<AmfData>) {
        let mut raw: *mut Data = std::ptr::null_mut();
        // SAFETY: a live component and a valid out pointer; a returned object carries one
        // reference, which `AmfData` gives back.
        let status = unsafe { (self.vtbl().query_output)(self.ptr(), &raw mut raw) };
        (status, NonNull::new(raw).map(AmfData))
    }

    pub fn drain(&self) -> Result<(), AmfResult> {
        // SAFETY: a live component.
        checked(unsafe { (self.vtbl().drain)(self.ptr()) })
    }

    pub fn caps(&self) -> Result<AmfCaps, AmfResult> {
        let mut raw: *mut Caps = std::ptr::null_mut();
        // SAFETY: a live component and a valid out pointer.
        let status = unsafe { (self.vtbl().get_caps)(self.ptr(), &raw mut raw) };
        checked(status)?;
        NonNull::new(raw).map(AmfCaps).ok_or(status)
    }
}

impl Drop for AmfComponent {
    fn drop(&mut self) {
        // SAFETY: a live component; `Terminate` ends its work, as the context's drop.
        let _ended = unsafe { (self.vtbl().terminate)(self.ptr()) };
        // SAFETY: gives back this wrapper's one reference after the component's work ended.
        let _count = unsafe { (self.vtbl().release)(self.ptr()) };
    }
}

/// An AMF surface: a frame to encode, or a region map in host memory.
pub struct AmfSurface(NonNull<Surface>);

impl AmfSurface {
    fn ptr(&self) -> *mut Surface {
        self.0.as_ptr()
    }

    fn vtbl(&self) -> &SurfaceVtbl {
        // SAFETY: the wrapper holds a live object.
        unsafe { vtable(self.ptr()) }
    }

    pub fn set(&self, name: PCWSTR, value: AmfVariant) -> Result<(), AmfResult> {
        // SAFETY: a live surface, a NUL-terminated name, a variant by value.
        checked(unsafe { (self.vtbl().set_property)(self.ptr(), name.as_ptr(), value) })
    }

    /// The presentation time in 100 ns units.
    pub fn set_pts(&self, pts: i64) {
        // SAFETY: a live surface.
        unsafe { (self.vtbl().set_pts)(self.ptr(), pts) };
    }

    /// The `AMF_MEMORY_TYPE` the surface's data lives in now.
    pub fn memory_type(&self) -> i32 {
        // SAFETY: a live surface.
        unsafe { (self.vtbl().get_memory_type)(self.ptr()) }
    }

    /// Moves the surface's data into memory of `kind` in place (`Convert`).
    pub fn convert(&self, kind: i32) -> Result<(), AmfResult> {
        // SAFETY: a live surface that no submitted frame holds (the caller's slot is free).
        checked(unsafe { (self.vtbl().convert)(self.ptr(), kind) })
    }

    /// The surface as the interface value of a property; the variant holds no reference.
    pub fn as_interface(&self) -> *mut Interface {
        self.ptr().cast::<Interface>()
    }

    /// The first plane's memory and its row pitch in bytes; `None` without a plane.
    pub fn plane(&self) -> Option<(NonNull<u8>, usize)> {
        // SAFETY: a live surface; the plane belongs to it and is not released here.
        let plane = unsafe { (self.vtbl().get_plane_at)(self.ptr(), 0) };
        if plane.is_null() {
            return None;
        }
        // SAFETY: a live plane of a live surface.
        let vtbl = unsafe { vtable(plane) };
        // SAFETY: a live plane.
        let native = unsafe { (vtbl.get_native)(plane) };
        // SAFETY: a live plane.
        let pitch = unsafe { (vtbl.get_h_pitch)(plane) };
        Some((NonNull::new(native.cast::<u8>())?, usize::try_from(pitch).ok()?))
    }
}

impl Drop for AmfSurface {
    fn drop(&mut self) {
        // SAFETY: gives back this wrapper's one reference.
        let _count = unsafe { (self.vtbl().release)(self.ptr()) };
    }
}

/// What `QueryOutput` handed out.
pub struct AmfData(NonNull<Data>);

impl AmfData {
    fn ptr(&self) -> *mut Data {
        self.0.as_ptr()
    }

    fn vtbl(&self) -> &DataVtbl {
        // SAFETY: the wrapper holds a live object.
        unsafe { vtable(self.ptr()) }
    }

    /// A number property of the packet, `None` where it has none.
    pub fn int(&self, name: PCWSTR) -> Option<i64> {
        let mut value = Variant(AmfVariant::empty());
        // SAFETY: a live object, a NUL-terminated name and a variant to fill.
        let status =
            unsafe { (self.vtbl().get_property)(self.ptr(), name.as_ptr(), &raw mut value.0) };
        checked(status).ok()?;
        value.int()
    }

    /// The packet's bytes as an `AMFBuffer`.
    pub fn buffer(&self) -> Result<AmfBuffer, AmfResult> {
        let mut raw: *mut c_void = std::ptr::null_mut();
        // SAFETY: a live object, the header's interface id and a valid out pointer; a returned
        // buffer carries one reference.
        let status =
            unsafe { (self.vtbl().query_interface)(self.ptr(), &IID_AMF_BUFFER, &raw mut raw) };
        checked(status)?;
        NonNull::new(raw.cast::<Buffer>()).map(AmfBuffer).ok_or(status)
    }
}

impl Drop for AmfData {
    fn drop(&mut self) {
        // SAFETY: gives back this wrapper's one reference.
        let _count = unsafe { (self.vtbl().release)(self.ptr()) };
    }
}

/// An `AMFBuffer`: encoded bytes in host memory.
pub struct AmfBuffer(NonNull<Buffer>);

impl AmfBuffer {
    fn ptr(&self) -> *mut Buffer {
        self.0.as_ptr()
    }

    fn vtbl(&self) -> &BufferVtbl {
        // SAFETY: the wrapper holds a live object.
        unsafe { vtable(self.ptr()) }
    }

    /// The bytes, valid while the buffer is.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: a live buffer.
        let size = unsafe { (self.vtbl().get_size)(self.ptr()) };
        // SAFETY: a live buffer.
        let native = unsafe { (self.vtbl().get_native)(self.ptr()) }.cast::<u8>();
        if native.is_null() || size == 0 {
            return &[];
        }
        // SAFETY: the buffer's memory holds `GetSize` bytes and stays while this reference
        // does, which the borrow ties the slice to.
        unsafe { std::slice::from_raw_parts(native, size) }
    }
}

impl Drop for AmfBuffer {
    fn drop(&mut self) {
        // SAFETY: gives back this wrapper's one reference.
        let _count = unsafe { (self.vtbl().release)(self.ptr()) };
    }
}

/// A component's capabilities.
pub struct AmfCaps(NonNull<Caps>);

impl AmfCaps {
    fn ptr(&self) -> *mut Caps {
        self.0.as_ptr()
    }

    fn vtbl(&self) -> &CapsVtbl {
        // SAFETY: the wrapper holds a live object.
        unsafe { vtable(self.ptr()) }
    }

    /// A capability property; `None` where the runtime does not have it.
    pub fn get(&self, name: PCWSTR) -> Option<Variant> {
        let mut value = Variant(AmfVariant::empty());
        // SAFETY: a live object, a NUL-terminated name and a variant to fill.
        let status =
            unsafe { (self.vtbl().get_property)(self.ptr(), name.as_ptr(), &raw mut value.0) };
        checked(status).ok().map(|()| value)
    }

    /// The input side: sizes and formats.
    pub fn input(&self) -> Result<AmfIoCaps, AmfResult> {
        let mut raw: *mut IoCaps = std::ptr::null_mut();
        // SAFETY: a live object and a valid out pointer.
        let status = unsafe { (self.vtbl().get_input_caps)(self.ptr(), &raw mut raw) };
        checked(status)?;
        NonNull::new(raw).map(AmfIoCaps).ok_or(status)
    }
}

impl Drop for AmfCaps {
    fn drop(&mut self) {
        // SAFETY: gives back this wrapper's one reference.
        let _count = unsafe { (self.vtbl().release)(self.ptr()) };
    }
}

/// The input or output side of a component's capabilities.
pub struct AmfIoCaps(NonNull<IoCaps>);

impl AmfIoCaps {
    fn ptr(&self) -> *mut IoCaps {
        self.0.as_ptr()
    }

    fn vtbl(&self) -> &IoCapsVtbl {
        // SAFETY: the wrapper holds a live object.
        unsafe { vtable(self.ptr()) }
    }

    /// The smallest and the largest width, then height.
    pub fn sizes(&self) -> ([i32; 2], [i32; 2]) {
        let (mut width, mut height) = ([0; 2], [0; 2]);
        let vtbl = self.vtbl();
        // SAFETY: a live object and two valid out pointers.
        unsafe { (vtbl.get_width_range)(self.ptr(), &raw mut width[0], &raw mut width[1]) };
        // SAFETY: a live object and two valid out pointers.
        unsafe { (vtbl.get_height_range)(self.ptr(), &raw mut height[0], &raw mut height[1]) };
        (width, height)
    }

    /// Whether the input takes surfaces of `format`.
    pub fn takes(&self, format: i32) -> bool {
        // SAFETY: a live object.
        let count = unsafe { (self.vtbl().get_num_of_formats)(self.ptr()) };
        (0..count).any(|index| {
            let (mut listed, mut native) = (0_i32, 0_u8);
            // SAFETY: a live object, an index below the count and two valid out pointers.
            let status = unsafe {
                (self.vtbl().get_format_at)(self.ptr(), index, &raw mut listed, &raw mut native)
            };
            status == AMF_OK && listed == format
        })
    }
}

impl Drop for AmfIoCaps {
    fn drop(&mut self) {
        // SAFETY: gives back this wrapper's one reference.
        let _count = unsafe { (self.vtbl().release)(self.ptr()) };
    }
}

/// A variant `GetProperty` filled, owning its interface value (module doc).
pub struct Variant(AmfVariant);

impl Variant {
    /// A number or a flag (as 0 or 1); `None` for other types.
    pub fn int(&self) -> Option<i64> {
        match self.0.kind {
            // SAFETY: the tag says the runtime wrote a number.
            AMF_VARIANT_INT64 => Some(unsafe { self.0.value.int64 }),
            // SAFETY: the tag says the runtime wrote a flag.
            AMF_VARIANT_BOOL => Some(i64::from(unsafe { self.0.value.boolean })),
            _ => None,
        }
    }

    /// The value as a buffer: the interface value asked for `AMFBuffer`.
    pub fn buffer(&self) -> Option<AmfBuffer> {
        if self.0.kind != AMF_VARIANT_INTERFACE {
            return None;
        }
        // SAFETY: the tag says the runtime wrote an interface pointer.
        let object = unsafe { self.0.value.interface };
        if object.is_null() {
            return None;
        }
        let mut raw: *mut c_void = std::ptr::null_mut();
        // SAFETY: the variant holds a reference to the live interface.
        let vtbl = unsafe { vtable(object) };
        // SAFETY: a live interface, the header's interface id and a valid out pointer; a
        // returned buffer carries a reference of its own.
        let status = unsafe { (vtbl.query_interface)(object, &IID_AMF_BUFFER, &raw mut raw) };
        checked(status).ok()?;
        NonNull::new(raw.cast::<Buffer>()).map(AmfBuffer)
    }
}

impl Drop for Variant {
    fn drop(&mut self) {
        if self.0.kind != AMF_VARIANT_INTERFACE {
            return;
        }
        // SAFETY: the tag says the runtime wrote an interface pointer.
        let object = unsafe { self.0.value.interface };
        if object.is_null() {
            return;
        }
        // SAFETY: the variant holds a reference to the live interface.
        let vtbl = unsafe { vtable(object) };
        // SAFETY: gives back the reference this variant owns (`AMFVariantClear` does the same).
        let _count = unsafe { (vtbl.release)(object) };
    }
}

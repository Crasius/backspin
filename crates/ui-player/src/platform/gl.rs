//! Decode to texture: puts a frame's planes into GL textures and draws them as RGB with the clip's
//! matrix and range, for 8- and 16-bit planes, with the colour description of the sequence header,
//! and for NVDEC's frames.
//!
//! - **Frames in system memory** (AMF's, oneVPL's, the tests' pattern backend's; bsp-media's
//!   `Frame`): three planes into `R8` (8-bit) or `R16` (10- and 12-bit) textures.
//! - **NVDEC's frames** (video memory): NV12 or P016, luma into the `R8`/`R16` texture and the
//!   interleaved chroma into an `RG8`/`RG16` texture, written by CUDA in place (tier 1) or uploaded
//!   from pinned host memory (tier 2; `bsp_decode::GlInterop`). P016 keeps the sample in the high
//!   bits, so its texture value times `65535 / 2^(16 - bit depth)` is the sample's code value. A
//!   4:4:4 frame has three planes of the picture's size, which go into the three `R8`/`R16`
//!   textures the same two ways and are drawn like the planes of a frame in system memory: every
//!   pixel reads its own chroma sample, nothing is subsampled on the way to the screen.
//!
//! The app renders with eframe's glow backend, so the textures live in egui's own GL context: the
//! surface uploads and paints inside an `egui_glow` paint callback, which has set the viewport to
//! the frame's rectangle and the scissor to its clip rect. Converting on the GPU keeps the upload
//! at 1.5 samples per pixel instead of four bytes. A frame's planes may have padded rows; the
//! upload reads them in place with `UNPACK_ROW_LENGTH` (GL 3.0), so nothing is repacked, and
//! restores the default row length egui's own uploads expect.
//!
//! Every glow call is `unsafe`, so this module lives under `platform/` (RS-DONT-03). The shaders
//! target GLSL 1.40 (desktop GL 3.1, what eframe's glutin context gives on Windows).

#![expect(unsafe_code, reason = "every glow call is unsafe; module doc")]

use crate::render::Colour;
use bsp_decode::{
    FrameLayout as Layout, GlInterop as Interop, GlTextures as Textures, GlTier as Tier,
    MAX_PLANES, VideoFrame,
};
use bsp_media::{Frame, Plane, PlaneRef};
use glow::HasContext;

/// How the textures hold the last frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Planes {
    /// Three planes (a frame in system memory).
    Three,
    /// Luma and interleaved chroma (NVDEC).
    Interleaved,
    /// Three planes of NVDEC's, at 4:4:4, in storage CUDA writes.
    Planar,
}

/// A texture of a GPU frame's plane: the texture, its internal format, its pixel format, its
/// width and height.
type PlaneTexture = (glow::Texture, u32, u32, usize, usize);

const VERTEX: &str = r"#version 140
out vec2 v_uv;
void main() {
    // A full-viewport triangle strip from the vertex id; no vertex buffer needed.
    vec2 corner = vec2(float(gl_VertexID & 1), float((gl_VertexID >> 1) & 1));
    v_uv = vec2(corner.x, 1.0 - corner.y);
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}
";

const FRAGMENT: &str = r"#version 140
in vec2 v_uv;
out vec4 color;
uniform sampler2D u_y;
uniform sampler2D u_u;
uniform sampler2D u_v;
// The interleaved chroma of an NV12 or P016 frame; read instead of u_u and u_v when u_interleaved.
uniform sampler2D u_uv;
uniform int u_interleaved;
// Texture value to code value: 255 for R8, 65535 for R16, 1023.98 for P016 at 10 bits.
uniform float u_code;
// Luma black, luma range, chroma centre, chroma range, in code values.
uniform vec4 u_range;
// R from V, G from U, G from V, B from U.
uniform vec4 u_matrix;
void main() {
    float y = (texture(u_y, v_uv).r * u_code - u_range.x) / u_range.y;
    vec2 c = u_interleaved != 0
        ? texture(u_uv, v_uv).rg
        : vec2(texture(u_u, v_uv).r, texture(u_v, v_uv).r);
    float u = (c.x * u_code - u_range.z) / u_range.w;
    float v = (c.y * u_code - u_range.z) / u_range.w;
    color = vec4(y + u_matrix.x * v, y - u_matrix.y * u - u_matrix.z * v, y + u_matrix.w * u, 1.0);
}
";

/// The GL objects of one video surface. Create, upload and paint on the thread that owns the GL
/// context; call [`YuvRenderer::destroy`] before the context goes away.
pub(crate) struct YuvRenderer {
    program: glow::Program,
    vertex_array: glow::VertexArray,
    planes: [glow::Texture; 3],
    /// The interleaved chroma texture of GPU frames.
    chroma: glow::Texture,
    /// Width, height, bytes per sample and plane kind of the textures' storage; another shape
    /// reallocates.
    shape: Option<(usize, usize, usize, Planes)>,
    /// Made at the first frame in video memory (`bsp_decode::GlInterop`).
    interop: Option<Interop>,
    locations: Locations,
}

struct Locations {
    interleaved: Option<glow::UniformLocation>,
    code: Option<glow::UniformLocation>,
    range: Option<glow::UniformLocation>,
    matrix: Option<glow::UniformLocation>,
}

impl YuvRenderer {
    pub(crate) fn new(gl: &glow::Context) -> Result<Self, String> {
        let program = link_program(gl)?;
        // SAFETY: a current GL context is the caller's contract (type doc).
        let vertex_array = unsafe { gl.create_vertex_array() }?;
        let planes = [create_plane(gl)?, create_plane(gl)?, create_plane(gl)?];
        let chroma = create_plane(gl)?;
        // SAFETY: `program` was just linked in this context.
        unsafe { gl.use_program(Some(program)) };
        for (unit, name) in [(0, "u_y"), (1, "u_u"), (2, "u_v"), (3, "u_uv")] {
            // SAFETY: `program` is linked; a missing uniform gives `None`, which GL ignores.
            let location = unsafe { gl.get_uniform_location(program, name) };
            // SAFETY: `program` is in use; sampler uniforms take an `i32` texture unit.
            unsafe { gl.uniform_1_i32(location.as_ref(), unit) };
        }
        let location = |name| {
            // SAFETY: `program` is linked in this context.
            unsafe { gl.get_uniform_location(program, name) }
        };
        let locations = Locations {
            interleaved: location("u_interleaved"),
            code: location("u_code"),
            range: location("u_range"),
            matrix: location("u_matrix"),
        };
        // SAFETY: unbinding the program is always valid.
        unsafe { gl.use_program(None) };
        Ok(Self { program, vertex_array, planes, chroma, shape: None, interop: None, locations })
    }

    /// Copies the frame's planes into the textures and sets its colour conversion.
    pub(crate) fn upload(
        &mut self,
        gl: &glow::Context,
        frame: &Frame,
        colour: &Colour,
    ) -> Result<(), String> {
        let bytes = if frame.bit_depth() > 8 { 2 } else { 1 };
        let shape = (frame.width(), frame.height(), bytes, Planes::Three);
        let reallocate = self.shape != Some(shape);
        if reallocate && let Some(interop) = &mut self.interop {
            interop.forget_textures();
        }
        // SAFETY: rows are addressed through the row length, so any alignment is valid.
        unsafe { gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1) };
        let mut result = Ok(());
        for (texture, plane) in self.planes.into_iter().zip([Plane::Y, Plane::U, Plane::V]) {
            let Some(data) = frame.plane(plane) else {
                result = Err(format!("the frame has no {plane:?} plane"));
                break;
            };
            if let Err(error) = upload_plane(gl, texture, &data, bytes, reallocate) {
                result = Err(error);
                break;
            }
        }
        // SAFETY: 0 is GL's default row length, which egui's own uploads assume.
        unsafe { gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0) };
        result?;
        self.shape = Some(shape);
        let code = if bytes == 2 { 65_535.0 } else { 255.0 };
        self.set_colour(gl, colour, frame.bit_depth(), code);
        Ok(())
    }

    /// Puts an NVDEC frame into the luma and chroma textures (module doc).
    pub(crate) fn upload_video(
        &mut self,
        gl: &glow::Context,
        frame: &VideoFrame,
        colour: &Colour,
    ) -> Result<(), String> {
        let layout = frame.layout();
        let kind = if layout.full_chroma { Planes::Planar } else { Planes::Interleaved };
        let shape = (layout.width, layout.height, layout.bytes(), kind);
        let textures = self.gpu_textures(&layout);
        let textures = &textures[..layout.planes()];
        if self.shape != Some(shape) {
            if let Some(interop) = &mut self.interop {
                interop.forget_textures();
            }
            allocate(gl, &layout, textures)?;
            self.shape = Some(shape);
        }
        let interop = match &mut self.interop {
            Some(interop) if interop.serves(frame) => interop,
            slot => {
                if let Some(old) = slot.take() {
                    old.destroy();
                }
                // SAFETY: a parameter query on the current context.
                let renderer = unsafe { gl.get_parameter_string(glow::RENDERER) };
                slot.insert(Interop::new(frame, &renderer))
            }
        };
        let mut names = [0; MAX_PLANES];
        for (name, texture) in names.iter_mut().zip(textures) {
            *name = texture.0.0.get();
        }
        interop.register(Textures { names, count: textures.len() });
        if interop.tier() == Tier::ZeroCopy {
            interop.copy_to_textures(frame).map_err(|error| error.to_string())?;
        } else {
            let packed = interop.copy_to_host(frame).map_err(|error| error.to_string())?;
            upload_packed(gl, &layout, textures, packed)?;
        }
        // 16-bit samples hold the value in the high bits (module doc).
        let code = if layout.bytes() == 2 {
            65_535.0 / f32::from(1_u16 << (16 - layout.bit_depth.clamp(8, 16)).min(15))
        } else {
            255.0
        };
        self.set_colour(gl, colour, layout.bit_depth, code);
        Ok(())
    }

    /// The textures of a GPU frame's planes, in the planes' order; the first
    /// [`Layout::planes`] count.
    fn gpu_textures(&self, layout: &Layout) -> [PlaneTexture; MAX_PLANES] {
        let (single, pair) =
            if layout.bytes() == 2 { (glow::R16, glow::RG16) } else { (glow::R8, glow::RG8) };
        let (width, height) = (layout.chroma_width(), layout.chroma_height());
        let [y, u, v] = self.planes;
        let luma = (y, single, glow::RED, layout.width, layout.height);
        if layout.full_chroma {
            [luma, (u, single, glow::RED, width, height), (v, single, glow::RED, width, height)]
        } else {
            let chroma = (self.chroma, pair, glow::RG, width, height);
            [luma, chroma, chroma]
        }
    }

    fn set_colour(&self, gl: &glow::Context, colour: &Colour, bit_depth: u8, code: f32) {
        let interleaved = i32::from(self.shape.is_some_and(|shape| shape.3 == Planes::Interleaved));
        let [black, luma, centre, chroma] = colour.range(bit_depth);
        let [rv, gu, gv, bu] = colour.matrix;
        // SAFETY: `program` belongs to this context.
        unsafe { gl.use_program(Some(self.program)) };
        // SAFETY: `program` is in use; the locations come from it (or are `None`).
        unsafe { gl.uniform_1_i32(self.locations.interleaved.as_ref(), interleaved) };
        // SAFETY: as above.
        unsafe { gl.uniform_1_f32(self.locations.code.as_ref(), code) };
        // SAFETY: as above.
        unsafe { gl.uniform_4_f32(self.locations.range.as_ref(), black, luma, centre, chroma) };
        // SAFETY: as above.
        unsafe { gl.uniform_4_f32(self.locations.matrix.as_ref(), rv, gu, gv, bu) };
        // SAFETY: unbinding the program is always valid.
        unsafe { gl.use_program(None) };
    }

    /// Draws the last uploaded frame over the current viewport.
    pub(crate) fn paint(&self, gl: &glow::Context) {
        if self.shape.is_none() {
            return;
        }
        // SAFETY: `program` belongs to this context.
        unsafe { gl.use_program(Some(self.program)) };
        // SAFETY: `vertex_array` belongs to this context; core profiles need one bound to draw.
        unsafe { gl.bind_vertex_array(Some(self.vertex_array)) };
        let [y, u, v] = self.planes;
        for (unit, texture) in (0u32..).zip([y, u, v, self.chroma]) {
            // SAFETY: units 0 to 3 exist on every GL 3 context.
            unsafe { gl.active_texture(glow::TEXTURE0 + unit) };
            // SAFETY: `texture` belongs to this context.
            unsafe { gl.bind_texture(glow::TEXTURE_2D, Some(texture)) };
        }
        // SAFETY: the program reads only `gl_VertexID` and the three bound samplers.
        unsafe { gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4) };
        // SAFETY: unbinding is always valid; egui sets its own state again after a callback.
        unsafe { gl.bind_vertex_array(None) };
        // SAFETY: as above.
        unsafe { gl.use_program(None) };
        // SAFETY: as above; leaves unit 0 active as egui expects.
        unsafe { gl.active_texture(glow::TEXTURE0) };
    }

    /// Frees the GL objects.
    pub(crate) fn destroy(self, gl: &glow::Context) {
        // CUDA lets go of the textures before GL deletes them.
        if let Some(interop) = self.interop {
            interop.destroy();
        }
        let [y, u, v] = self.planes;
        for texture in [y, u, v, self.chroma] {
            // SAFETY: each texture belongs to this context and is deleted once (`self` is moved).
            unsafe { gl.delete_texture(texture) };
        }
        // SAFETY: as above.
        unsafe { gl.delete_vertex_array(self.vertex_array) };
        // SAFETY: as above.
        unsafe { gl.delete_program(self.program) };
    }
}

fn create_plane(gl: &glow::Context) -> Result<glow::Texture, String> {
    // SAFETY: a current GL context is the caller's contract.
    let texture = unsafe { gl.create_texture() }?;
    // SAFETY: `texture` was just created in this context.
    unsafe { gl.bind_texture(glow::TEXTURE_2D, Some(texture)) };
    for (parameter, value) in [
        (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
        (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
    ] {
        let value = i32::try_from(value).map_err(|e| e.to_string())?;
        // SAFETY: a valid texture is bound to TEXTURE_2D; the pairs are valid GL enums.
        unsafe { gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value) };
    }
    Ok(texture)
}

fn upload_plane(
    gl: &glow::Context,
    texture: glow::Texture,
    plane: &PlaneRef<'_>,
    bytes: usize,
    reallocate: bool,
) -> Result<(), String> {
    let to_i32 = |value: usize| i32::try_from(value).map_err(|e| e.to_string());
    let rows = plane.stride * plane.height.saturating_sub(1);
    if !plane.stride.is_multiple_of(bytes) || plane.data.len() < rows + plane.width * bytes {
        return Err(format!("plane rows of {} bytes for {} samples", plane.stride, plane.width));
    }
    let (w, h) = (to_i32(plane.width)?, to_i32(plane.height)?);
    let row_length = to_i32(plane.stride / bytes)?;
    let (internal, kind) = if bytes == 2 {
        (glow::R16, glow::UNSIGNED_SHORT)
    } else {
        (glow::R8, glow::UNSIGNED_BYTE)
    };
    let pixels = glow::PixelUnpackData::Slice(Some(plane.data));
    // SAFETY: `texture` belongs to this context.
    unsafe { gl.bind_texture(glow::TEXTURE_2D, Some(texture)) };
    // SAFETY: rows start `stride` bytes apart (`PlaneRef` doc); the row length is in samples.
    unsafe { gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, row_length) };
    if reallocate {
        let format = i32::try_from(internal).map_err(|e| e.to_string())?;
        // SAFETY: `data` covers `height - 1` strides plus one row of `width` samples (bsp-media's
        // `Frame::plane`), which is what GL reads with this row length and alignment 1.
        unsafe {
            gl.tex_image_2d(glow::TEXTURE_2D, 0, format, w, h, 0, glow::RED, kind, pixels);
        }
    } else {
        // SAFETY: as above; the storage already has this size and format.
        unsafe {
            gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, w, h, glow::RED, kind, pixels);
        }
    }
    Ok(())
}

/// The sample type of a GPU frame's textures.
fn sample_kind(layout: &Layout) -> u32 {
    if layout.bytes() == 2 { glow::UNSIGNED_SHORT } else { glow::UNSIGNED_BYTE }
}

/// Gives `textures` the storage of `layout`'s planes.
fn allocate(gl: &glow::Context, layout: &Layout, textures: &[PlaneTexture]) -> Result<(), String> {
    let to_i32 = |value: usize| i32::try_from(value).map_err(|e| e.to_string());
    for &(texture, internal, format, width, height) in textures {
        let internal = i32::try_from(internal).map_err(|e| e.to_string())?;
        let (width, height) = (to_i32(width)?, to_i32(height)?);
        // SAFETY: `texture` belongs to this context.
        unsafe { gl.bind_texture(glow::TEXTURE_2D, Some(texture)) };
        // SAFETY: storage without data (`None`); CUDA or the next upload fills it.
        unsafe {
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                internal,
                width,
                height,
                0,
                format,
                sample_kind(layout),
                glow::PixelUnpackData::Slice(None),
            );
        }
    }
    Ok(())
}

/// Uploads the planes' rows from `packed`, plane after plane without padding (tier 2).
fn upload_packed(
    gl: &glow::Context,
    layout: &Layout,
    textures: &[PlaneTexture],
    packed: &[u8],
) -> Result<(), String> {
    let to_i32 = |value: usize| i32::try_from(value).map_err(|e| e.to_string());
    // SAFETY: tightly packed rows of any width.
    unsafe { gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1) };
    let mut rest = packed;
    for (index, &(texture, _, format, width, height)) in textures.iter().enumerate() {
        let (row, rows) = layout.plane(index);
        let (pixels, after) =
            rest.split_at_checked(row * rows).ok_or("the host copy misses a plane")?;
        rest = after;
        let (width, height) = (to_i32(width)?, to_i32(height)?);
        // SAFETY: `texture` belongs to this context.
        unsafe { gl.bind_texture(glow::TEXTURE_2D, Some(texture)) };
        // SAFETY: the storage has this size and format (`allocate`); `pixels` holds exactly its
        // rows, packed (`Interop::copy_to_host`).
        unsafe {
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                width,
                height,
                format,
                sample_kind(layout),
                glow::PixelUnpackData::Slice(Some(pixels)),
            );
        }
    }
    Ok(())
}

fn link_program(gl: &glow::Context) -> Result<glow::Program, String> {
    let vertex = compile(gl, glow::VERTEX_SHADER, VERTEX)?;
    let fragment = compile(gl, glow::FRAGMENT_SHADER, FRAGMENT)?;
    // SAFETY: a current GL context is the caller's contract.
    let program = unsafe { gl.create_program() }?;
    for shader in [vertex, fragment] {
        // SAFETY: both shaders compiled in this context.
        unsafe { gl.attach_shader(program, shader) };
    }
    // SAFETY: `program` has both stages attached.
    unsafe { gl.link_program(program) };
    // SAFETY: `program` belongs to this context.
    let linked = unsafe { gl.get_program_link_status(program) };
    // SAFETY: as above.
    let log = if linked { String::new() } else { unsafe { gl.get_program_info_log(program) } };
    for shader in [vertex, fragment] {
        // SAFETY: the shaders are attached to `program`; a linked program keeps its code.
        unsafe { gl.detach_shader(program, shader) };
        // SAFETY: each shader is deleted once.
        unsafe { gl.delete_shader(shader) };
    }
    if !linked {
        // SAFETY: `program` belongs to this context and is not used after this.
        unsafe { gl.delete_program(program) };
        return Err(format!("link: {log}"));
    }
    Ok(program)
}

fn compile(gl: &glow::Context, kind: u32, source: &str) -> Result<glow::Shader, String> {
    // SAFETY: a current GL context is the caller's contract.
    let shader = unsafe { gl.create_shader(kind) }?;
    // SAFETY: `shader` belongs to this context.
    unsafe { gl.shader_source(shader, source) };
    // SAFETY: as above.
    unsafe { gl.compile_shader(shader) };
    // SAFETY: as above.
    if unsafe { gl.get_shader_compile_status(shader) } {
        return Ok(shader);
    }
    // SAFETY: as above.
    let log = unsafe { gl.get_shader_info_log(shader) };
    // SAFETY: deleted once, not used after this.
    unsafe { gl.delete_shader(shader) };
    Err(format!("compile: {log}"))
}

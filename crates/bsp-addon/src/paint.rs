//! A view's paint list: what a view hands the app for one of its passes. The view writes it with
//! [`Writer`]; the app reads it with [`read`], as untrusted bytes it copied out of the section
//! first.
//!
//! ```text
//! u32 MAGIC | u64 serial | u64 answers | u8 next | f32 after | u8 cursor | u8 flags
//! | u32 own | own x 4 f32 | u32 textures | textures | u32 groups | groups | u32 len | copied text
//! texture: u64 serial | u64 id | u8 kind | u32 x | u32 y | u32 width | u32 height | RGBA bytes
//! group:   u64 anchor | 2 x f32 wanted size | u32 meshes | meshes
//! mesh:    4 x f32 clip | u64 texture | u32 vertices | u32 indices | vertices | indices
//! vertex:  2 x f32 position | 2 x f32 texture coordinate | 4 x u8 colour      (20 bytes)
//! ```
//!
//! - `serial` counts the view's lists from 1; `answers` is the number of the newest frame-in
//!   the pass had read.
//! - A group's meshes are in **anchor-local** points (the anchor's top left is the origin);
//!   the group of anchor [`FLOATING`] is in window coordinates.
//! - `own` are the rectangles outside its anchors that are the view's in this pass (an open
//!   dropdown's list).
//! - **Texture changes are sent until the app holds them.** A list the app never took (the
//!   view flipped again first) must not lose the font atlas: every change carries the serial
//!   of the list that had it first, and the view repeats those above the serial the frame-in
//!   says the app holds.
//!
//! What [`read`] checks is what the bytes alone can say: lengths, tags, caps. What needs the
//! app's state (an anchor's rectangle, the textures declared so far) is the receiver's part,
//! through [`Sink`]; both report a [`Refusal`].

use crate::frame::Rect;
use crate::wire::{self, Reader, Short};

pub const MAGIC: u32 = 0x3150_4352;
/// The anchor id of the floating group.
pub const FLOATING: u64 = u64::MAX;
/// Bytes of one vertex.
pub const VERTEX: usize = 20;

/// Our own caps: the paint list is untrusted input.
pub const MAX_LIST: usize = 8 << 20;
pub const MAX_TEXTURES: usize = 64;
pub const MAX_SIDE: u32 = 4096;
pub const MAX_OWN: usize = 16;
pub const MAX_COPIED: usize = 1 << 20;

/// `flags`: the view wants the keyboard (a text field has the focus).
pub const WANTS_KEYBOARD: u8 = 1;
/// `flags`: the focus left the view forward or backward (Tab at its last or first widget).
pub const FOCUS_LEFT_FORWARD: u8 = 2;
pub const FOCUS_LEFT_BACK: u8 = 4;

/// Why a paint list is dropped whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refusal {
    /// The bytes end inside a field.
    Short,
    /// Not a paint list, or bytes after its end.
    Malformed,
    /// Longer than [`MAX_LIST`].
    TooLong,
    /// An unknown tag (`next`, a texture's kind).
    Tag,
    /// More than [`MAX_TEXTURES`] textures alive or more than [`MAX_OWN`] own rectangles.
    TooMany,
    /// A texture wider or higher than [`MAX_SIDE`], empty, or a part outside its texture.
    TextureSize,
    /// A mesh or a part names a texture no change declared.
    UnknownTexture,
    /// A group names an anchor the app did not send, or one twice.
    UnknownAnchor,
    /// Indices that are no whole triangles.
    IndexCount,
    /// An index at or above the mesh's vertex count.
    IndexRange,
    /// A number that is not finite.
    NotFinite,
    /// A vertex outside its mesh's clip rectangle, or a clip rectangle outside its anchor's
    /// (the floating group: outside the window).
    Outside,
}

impl From<Short> for Refusal {
    fn from(_: Short) -> Self {
        Self::Short
    }
}

/// When the view wants its next frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    /// Not until input.
    Input,
    /// After this many seconds.
    After(f32),
    Now,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    pub serial: u64,
    pub answers: u64,
    pub next: Next,
    /// The cursor's shape, as the kit numbers egui's.
    pub cursor: u8,
    pub flags: u8,
}

/// A texture change. `kind`: [`Texture::WHOLE`], [`Texture::PART`] (at `at`) or
/// [`Texture::FREE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Texture<'a> {
    pub serial: u64,
    pub id: u64,
    pub kind: u8,
    pub at: [u32; 2],
    pub size: [u32; 2],
    pub rgba: &'a [u8],
}

impl Texture<'_> {
    pub const WHOLE: u8 = 0;
    pub const PART: u8 = 1;
    pub const FREE: u8 = 2;
}

/// A mesh's bytes: vertices of [`VERTEX`] bytes each and `u32` indices.
#[derive(Clone, Copy, Debug)]
pub struct Mesh<'a> {
    pub clip: Rect,
    pub texture: u64,
    pub vertices: &'a [u8],
    pub indices: &'a [u8],
}

/// What takes a list's parts in the order of its bytes. An `Err` ends the read.
pub trait Sink {
    fn own(&mut self, rect: Rect) -> Result<(), Refusal>;
    fn texture(&mut self, change: Texture<'_>) -> Result<(), Refusal>;
    fn group(&mut self, anchor: u64, wanted: [f32; 2]) -> Result<(), Refusal>;
    fn mesh(&mut self, mesh: Mesh<'_>) -> Result<(), Refusal>;
    fn copied(&mut self, text: &str) -> Result<(), Refusal>;
}

fn rect(r: &mut Reader<'_>) -> Result<Rect, Short> {
    Ok([r.f32()?, r.f32()?, r.f32()?, r.f32()?])
}

/// A list's head alone.
pub fn head(bytes: &[u8]) -> Result<Head, Refusal> {
    take_head(&mut Reader::new(bytes))
}

fn take_head(r: &mut Reader<'_>) -> Result<Head, Refusal> {
    if r.u32()? != MAGIC {
        return Err(Refusal::Malformed);
    }
    let (serial, answers, next, after) = (r.u64()?, r.u64()?, r.u8()?, r.f32()?);
    let next = match next {
        0 => Next::Input,
        1 if after.is_finite() && after >= 0.0 => Next::After(after),
        1 => return Err(Refusal::NotFinite),
        2 => Next::Now,
        _ => return Err(Refusal::Tag),
    };
    Ok(Head { serial, answers, next, cursor: r.u8()?, flags: r.u8()? })
}

/// Reads a whole list into `sink` (module doc).
pub fn read(bytes: &[u8], sink: &mut impl Sink) -> Result<Head, Refusal> {
    if bytes.len() > MAX_LIST {
        return Err(Refusal::TooLong);
    }
    let mut r = Reader::new(bytes);
    let head = take_head(&mut r)?;
    let own = r.count()?;
    if own > MAX_OWN {
        return Err(Refusal::TooMany);
    }
    for _ in 0..own {
        sink.own(rect(&mut r)?)?;
    }
    let textures = r.count()?;
    if textures > 4 * MAX_TEXTURES {
        return Err(Refusal::TooMany);
    }
    for _ in 0..textures {
        let (serial, id, kind) = (r.u64()?, r.u64()?, r.u8()?);
        let (at, size) = ([r.u32()?, r.u32()?], [r.u32()?, r.u32()?]);
        let pixels = match kind {
            Texture::FREE => 0,
            Texture::WHOLE | Texture::PART => {
                if size.contains(&0) || size.iter().any(|side| *side > MAX_SIDE) {
                    return Err(Refusal::TextureSize);
                }
                size[0] as usize * size[1] as usize * 4
            }
            _ => return Err(Refusal::Tag),
        };
        sink.texture(Texture { serial, id, kind, at, size, rgba: r.take(pixels)? })?;
    }
    for _ in 0..r.count()? {
        let anchor = r.u64()?;
        sink.group(anchor, [r.f32()?, r.f32()?])?;
        for _ in 0..r.count()? {
            let (clip, texture) = (rect(&mut r)?, r.u64()?);
            let (vertices, indices) = (r.count()?, r.count()?);
            if !indices.is_multiple_of(3) {
                return Err(Refusal::IndexCount);
            }
            let vertices = r.take(vertices.checked_mul(VERTEX).ok_or(Short)?)?;
            let indices = r.take(indices.checked_mul(4).ok_or(Short)?)?;
            sink.mesh(Mesh { clip, texture, vertices, indices })?;
        }
    }
    let copied = r.count()?;
    if copied > MAX_COPIED {
        return Err(Refusal::TooLong);
    }
    let copied = std::str::from_utf8(r.take(copied)?).map_err(|_| Refusal::Malformed)?;
    sink.copied(copied)?;
    if r.left() != 0 {
        return Err(Refusal::Malformed);
    }
    Ok(head)
}

/// Fills a caller's buffer with a list, part by part in the format's order: the head, the own
/// rectangles, the textures, the groups with their meshes, the copied text. A count is
/// written when its part begins and patched when the next part begins.
pub struct Writer<'a> {
    w: wire::Writer<'a>,
    /// Where the open count stands, and what it counted so far.
    count_at: usize,
    count: u32,
    /// The open group's mesh count, likewise.
    meshes_at: Option<(usize, u32)>,
}

impl<'a> Writer<'a> {
    /// Starts a list with its head and the own rectangles.
    pub fn new(out: &'a mut [u8], head: &Head, own: &[Rect]) -> Result<Self, Short> {
        let mut w = wire::Writer::new(out);
        w.u32(MAGIC)?;
        w.u64(head.serial)?;
        w.u64(head.answers)?;
        let (next, after) = match head.next {
            Next::Input => (0, 0.0),
            Next::After(after) => (1, after),
            Next::Now => (2, 0.0),
        };
        w.u8(next)?;
        w.f32(after)?;
        w.put(&[head.cursor, head.flags])?;
        w.count(own.len())?;
        for value in own.iter().flatten() {
            w.f32(*value)?;
        }
        let count_at = w.written();
        w.u32(0)?;
        Ok(Self { w, count_at, count: 0, meshes_at: None })
    }

    /// A texture change; all of them come before the first group.
    pub fn texture(&mut self, change: &Texture<'_>) -> Result<(), Short> {
        self.count += 1;
        self.w.u64(change.serial)?;
        self.w.u64(change.id)?;
        self.w.u8(change.kind)?;
        for value in change.at.into_iter().chain(change.size) {
            self.w.u32(value)?;
        }
        self.w.put(change.rgba)
    }

    /// Ends the textures; the groups follow.
    pub fn groups(&mut self) -> Result<(), Short> {
        self.w.patch_u32(self.count_at, self.count)?;
        self.count_at = self.w.written();
        self.count = 0;
        self.w.u32(0)
    }

    fn close_group(&mut self) -> Result<(), Short> {
        match self.meshes_at.take() {
            Some((at, meshes)) => self.w.patch_u32(at, meshes),
            None => Ok(()),
        }
    }

    /// Starts the group of `anchor`.
    pub fn group(&mut self, anchor: u64, wanted: [f32; 2]) -> Result<(), Short> {
        self.close_group()?;
        self.count += 1;
        self.w.u64(anchor)?;
        self.w.f32(wanted[0])?;
        self.w.f32(wanted[1])?;
        self.meshes_at = Some((self.w.written(), 0));
        self.w.u32(0)
    }

    /// Starts a mesh of the open group and hands out its vertex and index bytes to fill.
    pub fn mesh(
        &mut self,
        clip: Rect,
        texture: u64,
        vertices: usize,
        indices: usize,
    ) -> Result<&mut [u8], Short> {
        let Some((_, meshes)) = &mut self.meshes_at else { return Err(Short) };
        *meshes += 1;
        for value in clip {
            self.w.f32(value)?;
        }
        self.w.u64(texture)?;
        self.w.count(vertices)?;
        self.w.count(indices)?;
        let bytes = vertices.checked_mul(VERTEX).and_then(|v| v.checked_add(indices * 4));
        self.w.reserve(bytes.ok_or(Short)?)
    }

    /// Ends the list with the copied text and returns its length.
    pub fn finish(mut self, copied: &str) -> Result<usize, Short> {
        self.close_group()?;
        self.w.patch_u32(self.count_at, self.count)?;
        self.w.count(copied.len())?;
        self.w.put(copied.as_bytes())?;
        Ok(self.w.written())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Seen(Vec<String>);

    impl Sink for Seen {
        fn own(&mut self, rect: Rect) -> Result<(), Refusal> {
            self.0.push(format!("own {rect:?}"));
            Ok(())
        }
        fn texture(&mut self, change: Texture<'_>) -> Result<(), Refusal> {
            self.0.push(format!(
                "texture {} kind {} {}",
                change.id,
                change.kind,
                change.rgba.len()
            ));
            Ok(())
        }
        fn group(&mut self, anchor: u64, _: [f32; 2]) -> Result<(), Refusal> {
            self.0.push(format!("group {anchor}"));
            Ok(())
        }
        fn mesh(&mut self, mesh: Mesh<'_>) -> Result<(), Refusal> {
            self.0.push(format!("mesh {} {}", mesh.vertices.len(), mesh.indices.len()));
            Ok(())
        }
        fn copied(&mut self, text: &str) -> Result<(), Refusal> {
            self.0.push(format!("copied {text}"));
            Ok(())
        }
    }

    fn list(buf: &mut [u8]) -> usize {
        let head = Head { serial: 4, answers: 3, next: Next::After(0.5), cursor: 2, flags: 1 };
        let mut w = Writer::new(buf, &head, &[[1.0, 2.0, 3.0, 4.0]]).unwrap();
        let rgba = [255_u8; 16];
        let texture = Texture { serial: 4, id: 0, kind: 0, at: [0; 2], size: [2, 2], rgba: &rgba };
        w.texture(&texture).unwrap();
        w.texture(&Texture { kind: Texture::FREE, id: 9, size: [0; 2], rgba: &[], ..texture })
            .unwrap();
        w.groups().unwrap();
        w.group(7, [10.0, 20.0]).unwrap();
        w.mesh([0.0; 4], 0, 3, 3).unwrap().fill(0);
        w.mesh([0.0; 4], 0, 4, 6).unwrap().fill(0);
        w.group(FLOATING, [0.0; 2]).unwrap();
        w.finish("copy").unwrap()
    }

    #[test]
    fn a_list_round_trips_and_every_cut_is_refused() {
        let mut buf = [0_u8; 512];
        let len = list(&mut buf);
        let mut seen = Seen::default();
        let head = read(&buf[..len], &mut seen).unwrap();
        assert_eq!((head.serial, head.answers, head.next), (4, 3, Next::After(0.5)));
        assert_eq!(
            seen.0,
            [
                "own [1.0, 2.0, 3.0, 4.0]",
                "texture 0 kind 0 16",
                "texture 9 kind 2 0",
                "group 7",
                "mesh 60 12",
                "mesh 80 24",
                "group 18446744073709551615",
                "copied copy"
            ]
        );
        for cut in 0..len {
            assert_eq!(read(&buf[..cut], &mut Seen::default()), Err(Refusal::Short), "{cut}");
        }
        assert_eq!(read(&buf[..=len], &mut Seen::default()), Err(Refusal::Malformed));
        assert!(Writer::new(&mut [0_u8; 20], &head, &[]).is_err());
    }
}

//! A frame's meshes on the graphics card: all of them in one vertex and one index buffer, written
//! once a frame, so the driver gets two buffers a frame and not two a mesh.
//!
//! **Bound.** Each buffer has room for the largest frame lately drawn, rounded up to a power of
//! two, at least [`LEAST`]. A frame that needs less than an eighth of it gets a smaller one, so one
//! large frame does not hold its memory for good. At rest they hold the last frame.
#![expect(unsafe_code, reason = "D3D11 buffers and the copy into their mapped memory")]

use egui::epaint::{Mesh, Vertex};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_FLAG, D3D11_BIND_INDEX_BUFFER, D3D11_BIND_VERTEX_BUFFER, D3D11_BUFFER_DESC,
    D3D11_CPU_ACCESS_WRITE, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_DYNAMIC,
    ID3D11Buffer,
};

use super::Card;
use crate::error::{CallContext as _, DrawError, created};

/// The smallest buffer: the meshes of an ordinary page are larger.
const LEAST: u32 = 64 * 1024;
/// A buffer this many times the size of what a frame needs is too large.
const TOO_LARGE: u32 = 8;

/// Where a mesh lies in the two buffers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) first_vertex: i32,
    pub(crate) first_index: u32,
    pub(crate) indices: u32,
}

/// The buffers of the meshes.
#[derive(Default)]
pub(crate) struct Meshes {
    vertices: Option<Room>,
    indices: Option<Room>,
}

impl Meshes {
    /// Writes `meshes` into the buffers, one after another.
    pub(crate) fn fill<'a>(
        &mut self,
        card: &Card,
        meshes: impl Iterator<Item = &'a Mesh> + Clone,
    ) -> Result<(), DrawError> {
        let vertices = meshes.clone().map(|mesh| mesh.vertices.as_slice());
        Room::fill(&mut self.vertices, card, D3D11_BIND_VERTEX_BUFFER, vertices)?;
        let indices = meshes.map(|mesh| mesh.indices.as_slice());
        Room::fill(&mut self.indices, card, D3D11_BIND_INDEX_BUFFER, indices)
    }

    /// The vertex and the index buffer; none before the first mesh.
    pub(crate) fn buffers(&self) -> Option<(&ID3D11Buffer, &ID3D11Buffer)> {
        Some((&self.vertices.as_ref()?.buffer, &self.indices.as_ref()?.buffer))
    }
}

/// Where the meshes [`Meshes::fill`] wrote lie, asked in the same order.
#[derive(Default)]
pub(crate) struct Places {
    next: Place,
}

impl Places {
    pub(crate) fn next(&mut self, mesh: &Mesh) -> Result<Place, DrawError> {
        let (vertices, indices) = (mesh.vertices.len(), mesh.indices.len());
        let place = Place { indices: count(indices, "a mesh's indices")?, ..self.next };
        let vertices = i32::try_from(vertices).map_err(|_| DrawError::TooMuch(VERTICES))?;
        self.next.first_vertex =
            place.first_vertex.checked_add(vertices).ok_or(DrawError::TooMuch(VERTICES))?;
        self.next.first_index =
            place.first_index.checked_add(place.indices).ok_or(DrawError::TooMuch(INDICES))?;
        Ok(place)
    }
}

const VERTICES: &str = "a frame's vertices";
const INDICES: &str = "a frame's indices";

fn count(items: usize, what: &'static str) -> Result<u32, DrawError> {
    u32::try_from(items).map_err(|_| DrawError::TooMuch(what))
}

/// A dynamic buffer and how much it holds.
struct Room {
    buffer: ID3D11Buffer,
    bytes: u32,
}

impl Room {
    /// Writes `parts` one after another into `own`, made or made anew where its size does not fit.
    fn fill<'a, T: Plain + 'a>(
        own: &mut Option<Self>,
        card: &Card,
        kind: D3D11_BIND_FLAG,
        parts: impl Iterator<Item = &'a [T]> + Clone,
    ) -> Result<(), DrawError> {
        let items = parts.clone().map(<[T]>::len).sum::<usize>();
        if items == 0 {
            return Ok(());
        }
        let needed = count(items.saturating_mul(size_of::<T>()), "a frame's meshes")?;
        let room = match own.take() {
            Some(room) if !is_misfit(room.bytes, needed) => room,
            _ => Self::new(card, room_for(needed)?, kind)?,
        };
        let room = own.insert(room);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a dynamic buffer of this device's, not mapped; the out pointer is a valid local.
        // Discarding what it held gives memory no draw reads any more, so the call does not wait.
        unsafe {
            card.context.Map(&room.buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&raw mut mapped))
        }
        .context("Map(meshes)")?;
        let mut to = mapped.pData.cast::<T>();
        for part in parts {
            // SAFETY: the mapped memory has room for `needed` bytes, the sum of all parts, and is
            // aligned to 16 bytes; it is no memory of ours, so nothing overlaps.
            unsafe { std::ptr::copy_nonoverlapping(part.as_ptr(), to, part.len()) };
            // SAFETY: stays within, or one past, what the buffer holds (above).
            to = unsafe { to.add(part.len()) };
        }
        // SAFETY: mapped above, and the pointer into it is used no more.
        unsafe { card.context.Unmap(&room.buffer, 0) };
        Ok(())
    }

    fn new(card: &Card, bytes: u32, kind: D3D11_BIND_FLAG) -> Result<Self, DrawError> {
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: bytes,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: kind.0.cast_unsigned(),
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0.cast_unsigned(),
            ..D3D11_BUFFER_DESC::default()
        };
        let mut buffer = None;
        // SAFETY: the desc is a valid local; no first content; the out pointer is a valid local.
        unsafe { card.device.CreateBuffer(&raw const desc, None, Some(&raw mut buffer)) }
            .context("CreateBuffer(meshes)")?;
        Ok(Self { buffer: created("CreateBuffer(meshes)", buffer)?, bytes })
    }
}

/// Items the graphics card reads as they lie in memory.
trait Plain: Copy {}
/// Five words without a gap (`#[repr(C)]`: two positions and a colour).
impl Plain for Vertex {}
impl Plain for u32 {}

/// The buffer a frame of `needed` bytes gets.
fn room_for(needed: u32) -> Result<u32, DrawError> {
    needed.max(LEAST).checked_next_power_of_two().ok_or(DrawError::TooMuch("a frame's meshes"))
}

/// Whether a buffer of `bytes` is too small for `needed` bytes, or far too large.
fn is_misfit(bytes: u32, needed: u32) -> bool {
    bytes < needed || (bytes > LEAST && bytes / TOO_LARGE > needed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_grows_at_once_and_shrinks_only_far_below_its_size() {
        let room = |needed| room_for(needed).expect("far from the limit");
        assert_eq!((room(1), room(LEAST), room(LEAST + 1)), (LEAST, LEAST, 2 * LEAST));
        assert!(room_for(u32::MAX).is_err(), "more than one buffer takes");
        let large = room(1 << 20);
        let cases = [(1 << 20, false), ((1 << 20) + 1, true), (1 << 17, false), (1000, true)];
        for (needed, is_wrong) in cases {
            assert_eq!(is_misfit(large, needed), is_wrong, "{needed} of {large}");
        }
        assert!(!is_misfit(LEAST, 1), "the smallest buffer stays");
    }

    #[test]
    fn each_mesh_lies_behind_the_one_before_it() {
        let mesh = |vertices, indices| Mesh {
            vertices: vec![Vertex::default(); vertices],
            indices: vec![0; indices],
            ..Mesh::default()
        };
        let mut places = Places::default();
        assert_eq!(places.next(&mesh(4, 6)).ok(), Some(Place { indices: 6, ..Place::default() }));
        let second = Place { first_vertex: 4, first_index: 6, indices: 3 };
        assert_eq!(places.next(&mesh(3, 3)).ok(), Some(second));
        let third = Place { first_vertex: 7, first_index: 9, indices: 0 };
        assert_eq!(places.next(&mesh(0, 0)).ok(), Some(third));
    }
}

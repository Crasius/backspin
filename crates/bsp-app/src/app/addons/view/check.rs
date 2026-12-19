//! The paint list's check and copy (the paint list is untrusted input): one pass over the app's own
//! copy of a list that judges every field and builds the meshes the app draws. Safe code only.
//!
//! - **A list is taken whole or not at all.** The pass builds into [`Held`]'s spare half; only
//!   a list that passed every check becomes the shown one ([`Held::take`]). A refused list
//!   leaves the shown one as it was and reports its [`Refusal`].
//! - **What bounds a mesh** is its clip rectangle, which must lie inside its anchor's
//!   rectangle (the floating group: inside the window): the renderer's scissor then keeps
//!   every pixel there, wherever the vertices are. A vertex only has to be finite, since a
//!   scrolled list's rows reach out of their clip rectangle by design. A mesh whose vertices
//!   all lie inside its clip rectangle is marked `contained`: the app may then draw it under
//!   the anchor's wider clip rectangle and so merge the meshes of many anchors into one
//!   primitive.
//! - **Nothing is allocated after the first frames:** the meshes and their vectors are kept
//!   and refilled.

#![forbid(unsafe_code)]

use std::ops::Range;
use std::sync::Arc;

use bsp_addon::frame::{self, Anchor};
use bsp_addon::paint::{self, FLOATING, Head, MAX_TEXTURES, Refusal, Sink, Texture};
use egui::epaint::{Mesh, Vertex};
use egui::{Color32, Pos2, Rect, TextureId, Vec2};

/// How far a clip rectangle may reach out of its anchor, and a vertex out of its clip
/// rectangle and still count as inside (anti-aliasing puts vertices half a pixel out), in
/// points.
const SLACK: f32 = 1.0;

/// A mesh of the shown list.
pub struct Placed {
    pub mesh: Arc<Mesh>,
    /// The view's texture id; `mesh.texture_id` is the app's once it is placed.
    pub texture: u64,
    /// The clip rectangle in the anchor's coordinates.
    pub clip: Rect,
    pub contained: bool,
    /// The origin the mesh's positions stand at now.
    pub at: Vec2,
    pub mapped: bool,
}

pub struct Group {
    pub anchor: u64,
    /// The size the anchor would like: a sheet's frame follows it (`View::wanted`).
    pub wanted: Vec2,
    pub meshes: Range<usize>,
}

/// A texture change of a list, with its pixels converted.
pub struct Change {
    pub serial: u64,
    pub id: u64,
    pub kind: u8,
    pub at: [usize; 2],
    pub size: [usize; 2],
    pub pixels: Vec<Color32>,
}

/// One checked list.
#[derive(Default)]
pub struct List {
    pub head: Option<Head>,
    pub groups: Vec<Group>,
    pub meshes: Vec<Placed>,
    /// Meshes built so far; those behind it are kept for reuse.
    used: usize,
    pub own: Vec<Rect>,
    pub changes: Vec<Change>,
    pub copied: String,
}

/// The shown list and the spare one the next check builds into.
#[derive(Default)]
pub struct Held {
    pub shown: List,
    spare: List,
    /// The textures the view declared so far, with their sizes.
    pub textures: Vec<(u64, [u32; 2])>,
    /// The serial of the newest list whose texture changes were taken.
    pub textured: u64,
    /// `textures` as they were before the list under check.
    before: Vec<(u64, [u32; 2])>,
}

struct Pass<'a> {
    list: &'a mut List,
    anchors: &'a [Anchor],
    window: Rect,
    textures: Vec<(u64, [u32; 2])>,
    textured: u64,
    /// The open group's bounds in its own coordinates.
    bounds: Rect,
}

fn finite(rect: frame::Rect) -> Result<Rect, Refusal> {
    if rect.iter().all(|value| value.is_finite()) {
        Ok(Rect::from_min_max(Pos2::new(rect[0], rect[1]), Pos2::new(rect[2], rect[3])))
    } else {
        Err(Refusal::NotFinite)
    }
}

impl Sink for Pass<'_> {
    fn own(&mut self, rect: frame::Rect) -> Result<(), Refusal> {
        self.list.own.push(finite(rect)?.intersect(self.window));
        Ok(())
    }

    fn texture(&mut self, change: Texture<'_>) -> Result<(), Refusal> {
        let known = self.textures.iter().position(|(id, _)| *id == change.id);
        match (change.kind, known) {
            (Texture::WHOLE, Some(at)) => self.textures[at].1 = change.size,
            (Texture::WHOLE, None) if self.textures.len() >= MAX_TEXTURES => {
                return Err(Refusal::TooMany);
            }
            (Texture::WHOLE, None) => self.textures.push((change.id, change.size)),
            (Texture::PART, Some(at)) => {
                let whole = self.textures[at].1;
                let fits = |n: usize| change.at[n].checked_add(change.size[n]) <= Some(whole[n]);
                if !(fits(0) && fits(1)) {
                    return Err(Refusal::TextureSize);
                }
            }
            (Texture::FREE, Some(at)) => drop(self.textures.swap_remove(at)),
            _ => return Err(Refusal::UnknownTexture),
        }
        if change.serial > self.textured {
            let (pixels, _) = change.rgba.as_chunks::<4>();
            self.list.changes.push(Change {
                serial: change.serial,
                id: change.id,
                kind: change.kind,
                at: change.at.map(|n| n as usize),
                size: change.size.map(|n| n as usize),
                pixels: pixels.iter().map(|[r, g, b, a]| premultiplied(*r, *g, *b, *a)).collect(),
            });
        }
        Ok(())
    }

    fn group(&mut self, anchor: u64, wanted: [f32; 2]) -> Result<(), Refusal> {
        if self.list.groups.iter().any(|group| group.anchor == anchor) {
            return Err(Refusal::UnknownAnchor);
        }
        self.bounds = if anchor == FLOATING {
            self.window
        } else {
            let sent = self.anchors.iter().find(|sent| sent.id == anchor);
            let rect = sent.ok_or(Refusal::UnknownAnchor)?.rect;
            Rect::from_min_size(Pos2::ZERO, Vec2::new(rect[2] - rect[0], rect[3] - rect[1]))
        };
        if !wanted.iter().all(|value| value.is_finite()) {
            return Err(Refusal::NotFinite);
        }
        let start = self.list.used;
        self.list.groups.push(Group { anchor, wanted: wanted.into(), meshes: start..start });
        Ok(())
    }

    fn mesh(&mut self, mesh: paint::Mesh<'_>) -> Result<(), Refusal> {
        let clip = finite(mesh.clip)?;
        if !self.bounds.expand(SLACK).contains_rect(clip) {
            return Err(Refusal::Outside);
        }
        if !self.textures.iter().any(|(id, _)| *id == mesh.texture) {
            return Err(Refusal::UnknownTexture);
        }
        let list = &mut *self.list;
        if list.used == list.meshes.len() {
            list.meshes.push(Placed {
                mesh: Arc::default(),
                texture: 0,
                clip,
                contained: false,
                at: Vec2::ZERO,
                mapped: false,
            });
        }
        let placed = &mut list.meshes[list.used];
        // The frame that drew the last list this mesh was part of is over; nothing else holds it.
        let into = Arc::make_mut(&mut placed.mesh);
        into.vertices.clear();
        into.indices.clear();
        let (inside, mut contained) = (clip.expand(SLACK), true);
        for bytes in mesh.vertices.as_chunks::<{ paint::VERTEX }>().0 {
            let number = |at: usize| {
                let value =
                    f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
                if value.is_finite() { Ok(value) } else { Err(Refusal::NotFinite) }
            };
            let pos = Pos2::new(number(0)?, number(4)?);
            let uv = Pos2::new(number(8)?, number(12)?);
            contained &= inside.contains(pos);
            let color =
                Color32::from_rgba_premultiplied(bytes[16], bytes[17], bytes[18], bytes[19]);
            into.vertices.push(Vertex { pos, uv, color });
        }
        let count = u32::try_from(into.vertices.len()).map_err(|_| Refusal::IndexRange)?;
        for bytes in mesh.indices.as_chunks::<4>().0 {
            let index = u32::from_le_bytes(*bytes);
            if index >= count {
                return Err(Refusal::IndexRange);
            }
            into.indices.push(index);
        }
        into.texture_id = TextureId::default();
        (placed.texture, placed.clip, placed.contained) = (mesh.texture, clip, contained);
        (placed.at, placed.mapped) = (Vec2::ZERO, false);
        list.used += 1;
        if let Some(group) = list.groups.last_mut() {
            group.meshes.end = list.used;
        }
        Ok(())
    }

    fn copied(&mut self, text: &str) -> Result<(), Refusal> {
        self.list.copied.push_str(text);
        Ok(())
    }
}

fn premultiplied(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_premultiplied(r, g, b, a)
}

impl Held {
    /// Checks `bytes`, a list that answers a frame-in with `anchors` in a window of `window`,
    /// and makes it the shown one. A refused list changes nothing (module doc).
    pub fn take(
        &mut self,
        bytes: &[u8],
        anchors: &[Anchor],
        window: Rect,
    ) -> Result<Head, Refusal> {
        let list = &mut self.spare;
        list.groups.clear();
        list.own.clear();
        list.changes.clear();
        list.copied.clear();
        list.used = 0;
        self.before.clear();
        self.before.extend_from_slice(&self.textures);
        let mut pass = Pass {
            list,
            anchors,
            window,
            textures: std::mem::take(&mut self.textures),
            textured: self.textured,
            bounds: Rect::NOTHING,
        };
        let read = paint::read(bytes, &mut pass);
        self.textures = pass.textures;
        match read {
            Ok(head) => {
                self.spare.head = Some(head);
                std::mem::swap(&mut self.shown, &mut self.spare);
            }
            // What the refused list declared is forgotten with it.
            Err(_) => std::mem::swap(&mut self.textures, &mut self.before),
        }
        read
    }

    /// The meshes of the shown list's group for `anchor`.
    pub fn group(&self, anchor: u64) -> Option<&Group> {
        self.shown.groups.iter().find(|group| group.anchor == anchor)
    }
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;

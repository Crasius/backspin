//! Placing a view's checked list in the app's frame: its textures as textures of the app, its
//! meshes at this frame's anchors on the view's own layer, the floating group on a layer above the
//! app's panels.
//!
//! - **Position.** A mesh's positions stand at the origin it was last drawn at
//!   ([`Placed::at`]); a mesh whose anchor moved is shifted by the difference, in place. The
//!   mesh is shared with egui's layer for the rest of the frame and is the app's alone again
//!   by the next one, so the shift copies nothing.
//! - **Primitives.** Meshes that follow each other with the same clip rectangle and texture
//!   merge in egui's tessellator. A contained mesh (`check`) is drawn under its anchor's own
//!   clip rectangle, which all cards of a grid share, so their meshes merge.

use std::sync::Arc;

use bsp_addon::frame::Anchor;
use bsp_addon::paint::{FLOATING, Texture};
use egui::epaint::ImageDelta;
use egui::{ColorImage, Context, Id, LayerId, Order, Pos2, Rect, Shape, TextureId, TextureOptions};

use super::check::{Change, Held, Placed};

/// The app's texture for each of the view's.
#[derive(Default)]
pub struct Textures {
    map: Vec<(u64, TextureId)>,
}

impl Textures {
    /// Applies the newest list's texture changes; `held.textured` remembers how far.
    pub fn apply(&mut self, ctx: &Context, held: &mut Held) {
        let manager = ctx.tex_manager();
        let mut manager = manager.write();
        for change in held.shown.changes.drain(..).filter(|change| change.serial > held.textured) {
            let Change { id, kind, at, size, pixels, .. } = change;
            let known = self.map.iter().position(|(view, _)| *view == id);
            let image = || ColorImage::new(size, pixels);
            match (kind, known) {
                (Texture::WHOLE, None) => {
                    let name = format!("view texture {id}");
                    let app = manager.alloc(name, image().into(), TextureOptions::LINEAR);
                    self.map.push((id, app));
                }
                (Texture::WHOLE, Some(n)) => {
                    let delta = ImageDelta::full(image(), TextureOptions::LINEAR);
                    manager.set(self.map[n].1, delta);
                }
                (Texture::PART, Some(n)) => {
                    let delta = ImageDelta::partial(at, image(), TextureOptions::LINEAR);
                    manager.set(self.map[n].1, delta);
                }
                (Texture::FREE, Some(n)) => manager.free(self.map.swap_remove(n).1),
                _ => {}
            }
        }
        held.textured = held.shown.head.map_or(held.textured, |head| head.serial);
    }

    fn of(&self, id: u64) -> Option<TextureId> {
        self.map.iter().find(|(view, _)| *view == id).map(|(_, app)| *app)
    }

    /// Frees every texture of the view (it closed).
    pub fn free(&mut self, ctx: &Context) {
        let manager = ctx.tex_manager();
        let mut manager = manager.write();
        for (_, app) in self.map.drain(..) {
            manager.free(app);
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }
}

/// What one frame's placing did, for the frame log and the host's assertions.
#[derive(Clone, Copy, Debug, Default)]
pub struct Placement {
    /// Runs of meshes with one clip rectangle and texture: the primitives the view adds.
    pub primitives: u32,
    /// Anchors that were not in the frame before, and how many of them had meshes to draw.
    pub new_anchors: u16,
    pub new_painted: u16,
    /// Meshes whose positions did not stand at their anchor after placing; always 0.
    pub misplaced: u32,
    /// Meshes that had to be copied to be moved, because something else still held them.
    pub copied: u32,
}

/// Brings `placed` to `origin` and to the app's texture; false when its texture is gone.
fn settle(placed: &mut Placed, origin: Pos2, textures: &Textures, copied: &mut u32) -> bool {
    let shift = origin.to_vec2() - placed.at;
    if shift != egui::Vec2::ZERO || !placed.mapped {
        let Some(texture) = textures.of(placed.texture) else { return false };
        *copied += u32::from(Arc::strong_count(&placed.mesh) > 1);
        let mesh = Arc::make_mut(&mut placed.mesh);
        mesh.texture_id = texture;
        if shift != egui::Vec2::ZERO {
            mesh.translate(shift);
        }
        (placed.at, placed.mapped) = (origin.to_vec2(), true);
    }
    true
}

/// The layer of view `view`'s meshes on `order`, and the one of its floating group above the
/// app's panels.
pub fn layers(view: u64, order: Order) -> [LayerId; 2] {
    [
        LayerId::new(order, Id::unique(("bsp-view", view))),
        LayerId::new(Order::Foreground, Id::unique(("bsp-view-top", view))),
    ]
}

/// Adds the shown list's meshes for this frame's `anchors` (module doc). `fresh` tells
/// whether an anchor was not in the frame before.
pub fn place(
    ctx: &Context,
    (view, order): (u64, Order),
    held: &mut Held,
    textures: &Textures,
    anchors: &[Anchor],
    fresh: impl Fn(u64) -> bool,
) -> Placement {
    let mut done = Placement::default();
    let window = ctx.content_rect();
    let [layer, above] = layers(view, order).map(|layer| ctx.layer_painter(layer));
    let mut last: Option<(Rect, TextureId)> = None;
    let whole = Anchor { id: FLOATING, rect: [0.0; 4], clip: [0.0; 4] };
    for anchor in anchors.iter().chain([&whole]) {
        let floating = anchor.id == FLOATING;
        let Some(range) = held.group(anchor.id).map(|group| group.meshes.clone()) else {
            done.new_anchors += u16::from(!floating && fresh(anchor.id));
            continue;
        };
        if !floating && fresh(anchor.id) {
            done.new_anchors += 1;
            done.new_painted += u16::from(!range.is_empty());
        }
        let origin = Pos2::new(anchor.rect[0], anchor.rect[1]);
        let [left, top, right, bottom] = anchor.clip;
        let bounds = if floating {
            window
        } else {
            Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom))
        };
        for placed in &mut held.shown.meshes[range] {
            if !settle(placed, origin, textures, &mut done.copied) {
                continue;
            }
            done.misplaced += u32::from(placed.at != origin.to_vec2());
            let clip = if placed.contained && !floating {
                bounds
            } else {
                placed.clip.translate(origin.to_vec2()).intersect(bounds)
            };
            if !clip.is_positive() {
                continue;
            }
            let run = (clip, placed.mesh.texture_id);
            done.primitives += u32::from(last != Some(run));
            last = Some(run);
            let painter = if floating { &above } else { &layer };
            painter.with_clip_rect(clip).add(Shape::Mesh(Arc::clone(&placed.mesh)));
        }
    }
    done
}

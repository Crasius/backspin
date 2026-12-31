//! A drawing as triangles: one [`Mesh`] with a colour per vertex, in pixels of the drawing's own
//! rectangle. The app copies the vertices into an `egui::Mesh` and paints it; an export
//! rasterises the same triangles ([`crate::raster`]). So preview and export agree, with no texture
//! and no shader.
//!
//! - **Colours** are straight (not premultiplied) RGBA; the app converts with
//!   `Color32::from_rgba_unmultiplied`.
//! - **Anti-aliasing** is a one-pixel fringe whose outer vertices are transparent, the way
//!   egui's own tessellator feathers: a ribbon gets one on each side, a filled shape one around
//!   it. A line thinner than a pixel keeps the fringe and loses opacity instead.
//! - **Reuse.** A mesh keeps its buffers; building a frame into a mesh that has grown allocates
//!   nothing.
//! - **Cuts.** A shape is cut at a level or an upright line by cutting its triangles
//!   ([`Mesh::keep`]), with the same one-pixel fringe across the line: a cap filled to its press
//!   depth, an outline lit up to it. The corners of the triangles a cut took apart stay in the
//!   vertex list, unused.
//! - `walk` (module `walk`): the shapes of a [`backspin_contract::drawing::Drawing`] as
//!   triangles, with the words between them.
//! - `surface` (module `surface`): a form with grounds, a line and a shade.

mod body;
mod ground;
mod shade;
mod stroke;
mod surface;
mod walk;

pub use surface::{Pictured, surface, veil};
pub use walk::{Between, Cut, Scales, Word, walk, without_triangles};

/// Half the width of the anti-aliasing fringe, in pixels.
const FEATHER: f32 = 0.5;
/// Two points closer than this, in pixels, are one point.
const SAME_POINT: f32 = 0.01;
/// The longest a ribbon's corner reaches beyond its half width, as a factor.
const MITER_LIMIT: f32 = 2.0;

/// Which way a line runs that cuts a mesh ([`Mesh::keep`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// At a number of pixels from the left.
    Upright,
    /// At a number of pixels from the top.
    Level,
}

/// One corner of a triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    /// Pixels from the part's top left corner.
    pub pos: [f32; 2],
    /// Straight RGBA.
    pub colour: [u8; 4],
}

/// One point of a ribbon or of a shape's outline.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Node {
    pos: [f32; 2],
    /// Half the ribbon's width here, in pixels.
    half: f32,
    colour: [u8; 4],
}

/// Triangles with a colour per vertex (module doc).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    /// Three indices into `vertices` per triangle.
    pub indices: Vec<u32>,
    /// The points of the ribbon or outline being made.
    nodes: Vec<Node>,
    /// The triangles a cut takes apart, while it does.
    cut: Vec<u32>,
    /// What a surface is laid out with.
    works: surface::Works,
}

/// The corners of a triangle cut by level lines: at most three, plus one per cut.
#[derive(Clone, Copy)]
struct Polygon {
    corners: [Vertex; 6],
    count: usize,
}

impl Polygon {
    const EMPTY: Self = Self { corners: [Vertex { pos: [0.0; 2], colour: [0; 4] }; 6], count: 0 };

    fn of(corners: [Vertex; 3]) -> Self {
        let mut polygon = Self::EMPTY;
        for corner in corners {
            polygon.push(corner);
        }
        polygon
    }

    fn corners(&self) -> &[Vertex] {
        self.corners.get(..self.count).unwrap_or(&[])
    }

    fn push(&mut self, corner: Vertex) {
        if let Some(place) = self.corners.get_mut(self.count) {
            *place = corner;
            self.count += 1;
        }
    }

    /// The part of the polygon where `side` is not negative; a corner on a cut edge takes the
    /// colour between the edge's two ends.
    fn cut(&self, side: impl Fn(&Vertex) -> f32) -> Self {
        let mut kept = Self::EMPTY;
        let corners = self.corners();
        for (at, from) in corners.iter().enumerate() {
            let Some(to) = corners.get((at + 1) % corners.len()) else { break };
            let (near, far) = (side(from), side(to));
            if near >= 0.0 {
                kept.push(*from);
            }
            if (near >= 0.0) != (far >= 0.0) {
                kept.push(between(from, to, near / (near - far)));
            }
        }
        kept
    }
}

/// The vertex `t` of the way from `from` to `to`.
fn between(from: &Vertex, to: &Vertex, t: f32) -> Vertex {
    let mut colour = [0; 4];
    for ((channel, a), b) in colour.iter_mut().zip(from.colour).zip(to.colour) {
        let mixed = f32::from(a) + (f32::from(b) - f32::from(a)) * t;
        *channel = unit_to_byte(mixed / 255.0);
    }
    Vertex { pos: along(from.pos, sub(to.pos, from.pos), t), colour }
}

/// `0..=1` as a byte.
fn unit_to_byte(unit: f32) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 before the cast"
    )]
    let byte = (unit.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn along(at: [f32; 2], direction: [f32; 2], by: f32) -> [f32; 2] {
    [at[0] + direction[0] * by, at[1] + direction[1] * by]
}

/// `v` with length 1; zero stays zero.
fn unit(v: [f32; 2]) -> [f32; 2] {
    let length = v[0].hypot(v[1]);
    if length > 0.0 { [v[0] / length, v[1] / length] } else { [0.0; 2] }
}

fn is_zero(v: [f32; 2]) -> bool {
    v[0] == 0.0 && v[1] == 0.0
}

/// `colour` with its alpha scaled by `by`.
fn faded(colour: [u8; 4], by: f32) -> [u8; 4] {
    let [r, g, b, a] = colour;
    [r, g, b, unit_to_byte(f32::from(a) / 255.0 * by)]
}

impl Mesh {
    /// Empties the mesh and keeps its buffers.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.nodes.clear();
        self.cut.clear();
    }

    fn vertex(&mut self, pos: [f32; 2], colour: [u8; 4]) -> u32 {
        let index = u32::try_from(self.vertices.len()).unwrap_or(u32::MAX);
        self.vertices.push(Vertex { pos, colour });
        index
    }

    fn triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend([a, b, c]);
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend([a, b, c, a, c, d]);
    }

    /// Adds a point to the ribbon or outline being made; one at the place of the last is left
    /// out.
    fn node(&mut self, pos: [f32; 2], half: f32, colour: [u8; 4]) {
        let same = self.nodes.last().is_some_and(|last| {
            let [dx, dy] = sub(pos, last.pos);
            dx.abs() < SAME_POINT && dy.abs() < SAME_POINT
        });
        if !same {
            self.nodes.push(Node { pos, half, colour });
        }
    }

    /// The direction in which the ribbon goes on from node `at`; none at its end.
    fn onward(&self, at: usize, closed: bool) -> [f32; 2] {
        let count = self.nodes.len();
        let pos = |index: usize| self.nodes.get(index % count.max(1)).map_or([0.0; 2], |n| n.pos);
        if at + 1 < count || closed { unit(sub(pos(at + 1), pos(at))) } else { [0.0; 2] }
    }

    /// The direction across the ribbon at a node it comes to `before` and leaves `after`, and how far
    /// the corner reaches for a half width of 1.
    fn across(before: [f32; 2], after: [f32; 2]) -> ([f32; 2], f32) {
        let mut direction = unit([before[0] + after[0], before[1] + after[1]]);
        if is_zero(direction) {
            // A turn straight back: the corner is square across the way in.
            direction = if is_zero(after) { before } else { after };
        }
        let normal = [-direction[1], direction[0]];
        let edge = if is_zero(after) { before } else { after };
        let cos = (normal[0] * -edge[1] + normal[1] * edge[0]).abs();
        (normal, (1.0 / cos.max(1.0 / MITER_LIMIT)).min(MITER_LIMIT))
    }

    /// Turns the nodes into a ribbon with a fringe on both sides and forgets them. `closed`
    /// joins the last node to the first.
    fn ribbon(&mut self, closed: bool) {
        let count = self.nodes.len();
        if count >= 2 {
            let mut previous: Option<[u32; 4]> = None;
            let mut first = None;
            let mut before = if closed { self.onward(count - 1, closed) } else { [0.0; 2] };
            for at in 0..count {
                let Some(node) = self.nodes.get(at).copied() else { break };
                let after = self.onward(at, closed);
                let (normal, reach) = Self::across(before, after);
                before = after;
                // A line under one pixel wide keeps the fringe and thins by opacity.
                let cover = (node.half * 2.0).min(1.0);
                let inner = (node.half - FEATHER).max(0.0) * reach;
                let outer = (node.half.max(FEATHER) + FEATHER) * reach;
                let solid = faded(node.colour, cover);
                let clear = faded(node.colour, 0.0);
                let row = [
                    self.vertex(along(node.pos, normal, -outer), clear),
                    self.vertex(along(node.pos, normal, -inner), solid),
                    self.vertex(along(node.pos, normal, inner), solid),
                    self.vertex(along(node.pos, normal, outer), clear),
                ];
                if let Some(before) = previous {
                    self.join(before, row);
                }
                first = first.or(Some(row));
                previous = Some(row);
            }
            if closed && let (Some(last), Some(first)) = (previous, first) {
                self.join(last, first);
            }
        }
        self.nodes.clear();
    }

    /// The three bands between two cross-sections of a ribbon.
    fn join(&mut self, from: [u32; 4], to: [u32; 4]) {
        for (a, b) in [(0, 1), (1, 2), (2, 3)] {
            if let (Some(&a0), Some(&b0), Some(&a1), Some(&b1)) =
                (from.get(a), from.get(b), to.get(a), to.get(b))
            {
                self.quad(a0, b0, b1, a1);
            }
        }
    }

    /// The place of node `index` of the closed outline the nodes make.
    fn corner(&self, index: usize) -> [f32; 2] {
        self.nodes.get(index % self.nodes.len().max(1)).map_or([0.0; 2], |node| node.pos)
    }

    /// Which way the closed outline of the nodes runs: 1 or -1, the factor that turns an edge's
    /// normal outward.
    fn winding(&self) -> f32 {
        let area: f32 = (0..self.nodes.len())
            .map(|at| {
                let (a, b) = (self.corner(at), self.corner(at + 1));
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        if area >= 0.0 { 1.0 } else { -1.0 }
    }

    /// The direction out of the closed outline at node `at`.
    fn outward(&self, at: usize, winding: f32) -> [f32; 2] {
        let count = self.nodes.len();
        let edge = unit(sub(self.corner(at + 1), self.corner(at + count - 1)));
        [edge[1] * winding, -edge[0] * winding]
    }

    /// Fills the convex outline the nodes make, with a fringe around it, and forgets them.
    fn fill(&mut self) {
        let count = self.nodes.len();
        if count >= 3 {
            let winding = self.winding();
            let colour = self.nodes.first().map_or([0; 4], |node| node.colour);
            #[expect(clippy::cast_precision_loss, reason = "a handful of points")]
            let centre = self.nodes.iter().fold([0.0f32; 2], |sum, node| {
                [sum[0] + node.pos[0] / count as f32, sum[1] + node.pos[1] / count as f32]
            });
            let hub = self.vertex(centre, colour);
            let (mut previous, mut first): (Option<[u32; 2]>, Option<[u32; 2]>) = (None, None);
            for at in 0..count {
                let here = self.corner(at);
                let normal = self.outward(at, winding);
                let pair = [
                    self.vertex(along(here, normal, -FEATHER), colour),
                    self.vertex(along(here, normal, FEATHER), faded(colour, 0.0)),
                ];
                if let Some([inner, outer]) = previous {
                    self.triangle(hub, inner, pair[0]);
                    self.quad(inner, outer, pair[1], pair[0]);
                }
                first = first.or(Some(pair));
                previous = Some(pair);
            }
            if let (Some([inner, outer]), Some(first)) = (previous, first) {
                self.triangle(hub, inner, first[0]);
                self.quad(inner, outer, first[1], first[0]);
            }
        }
        self.nodes.clear();
    }

    /// The points of a circle around `centre` as nodes, from `from` to `to` of a full turn.
    fn arc(&mut self, centre: [f32; 2], radius: f32, turn: (f32, f32), half: f32, colour: [u8; 4]) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a small positive count of steps"
        )]
        let steps =
            ((radius * 1.5).ceil().clamp(8.0, 48.0) * (turn.1 - turn.0)).ceil().max(1.0) as u32;
        let whole = (turn.1 - turn.0 - 1.0).abs() < f32::EPSILON;
        for step in 0..=steps {
            if whole && step == steps {
                break;
            }
            #[expect(clippy::cast_precision_loss, reason = "at most 48 steps")]
            let angle =
                (turn.0 + (turn.1 - turn.0) * step as f32 / steps as f32) * std::f32::consts::TAU;
            self.node(along(centre, [angle.cos(), angle.sin()], radius), half, colour);
        }
    }

    /// A filled circle.
    pub fn disc(&mut self, centre: [f32; 2], radius: f32, colour: [u8; 4]) {
        self.arc(centre, radius, (0.0, 1.0), 0.0, colour);
        self.fill();
    }

    /// A circle's line, whole or in `dashes` dashes with gaps of their own length.
    pub fn circle(
        &mut self,
        centre: [f32; 2],
        radius: f32,
        half: f32,
        colour: [u8; 4],
        dashes: u8,
    ) {
        if dashes == 0 {
            self.arc(centre, radius, (0.0, 1.0), half, colour);
            self.ribbon(true);
            return;
        }
        let dash = 1.0 / f32::from(dashes);
        for index in 0..dashes {
            let from = dash * f32::from(index);
            self.arc(centre, radius, (from, from + dash / 2.0), half, colour);
            self.ribbon(false);
        }
    }

    /// The outline of a rectangle with round corners as nodes.
    fn round_rect(
        &mut self,
        min: [f32; 2],
        max: [f32; 2],
        radius: f32,
        half: f32,
        colour: [u8; 4],
    ) {
        let radius = radius.min((max[0] - min[0]) / 2.0).min((max[1] - min[1]) / 2.0).max(0.0);
        let corners = [
            ([max[0] - radius, min[1] + radius], 0.75),
            ([max[0] - radius, max[1] - radius], 0.0),
            ([min[0] + radius, max[1] - radius], 0.25),
            ([min[0] + radius, min[1] + radius], 0.5),
        ];
        for (centre, from) in corners {
            self.arc(centre, radius, (from, from + 0.25), half, colour);
        }
        // The last corner's end is the first one's start.
        let closes = self.nodes.first().zip(self.nodes.last()).is_some_and(|(first, last)| {
            let [dx, dy] = sub(first.pos, last.pos);
            dx.abs() < SAME_POINT && dy.abs() < SAME_POINT
        });
        if closes {
            self.nodes.pop();
        }
    }

    /// A filled rectangle with round corners.
    pub fn plate(&mut self, min: [f32; 2], max: [f32; 2], radius: f32, colour: [u8; 4]) {
        self.round_rect(min, max, radius, 0.0, colour);
        self.fill();
    }

    /// The line of a rectangle with round corners, `width` wide, inside its edge.
    pub fn frame(
        &mut self,
        min: [f32; 2],
        max: [f32; 2],
        radius: f32,
        width: f32,
        colour: [u8; 4],
    ) {
        let half = width / 2.0;
        let (min, max) = (along(min, [1.0, 1.0], half), along(max, [1.0, 1.0], -half));
        if max[0] > min[0] && max[1] > min[1] {
            self.round_rect(min, max, radius - half, half, colour);
            self.ribbon(true);
        }
    }

    /// A filled shape whose outline nowhere bends inwards.
    pub fn convex(&mut self, corners: &[[f32; 2]], colour: [u8; 4]) {
        for corner in corners {
            self.node(*corner, 0.0, colour);
        }
        self.fill();
    }

    /// A glow around a rectangle with round corners: `colour` at its edge, clear `reach`
    /// pixels outside it.
    pub fn halo(&mut self, min: [f32; 2], max: [f32; 2], radius: f32, reach: f32, colour: [u8; 4]) {
        self.round_rect(min, max, radius, 0.0, colour);
        let count = self.nodes.len();
        if count >= 3 && reach > 0.0 {
            let winding = self.winding();
            let (mut previous, mut first): (Option<[u32; 2]>, Option<[u32; 2]>) = (None, None);
            for at in 0..count {
                let here = self.corner(at);
                let far = along(here, self.outward(at, winding), reach);
                let pair = [self.vertex(here, colour), self.vertex(far, faded(colour, 0.0))];
                if let Some([inner, outer]) = previous {
                    self.quad(inner, outer, pair[1], pair[0]);
                }
                first = first.or(Some(pair));
                previous = Some(pair);
            }
            if let (Some([inner, outer]), Some(first)) = (previous, first) {
                self.quad(inner, outer, first[1], first[0]);
            }
        }
        self.nodes.clear();
    }

    /// Keeps of the triangles from index `first` on what lies on the side `toward` of the `line`
    /// at `at` (1 is right of it or below it, -1 left of it or above it): whole where it is more
    /// than half a pixel inside, fading to clear over the pixel around the line.
    pub fn keep(&mut self, first: usize, (line, at): (Line, f32), toward: f32) {
        let axis = usize::from(line == Line::Level);
        if first >= self.indices.len() {
            return;
        }
        let mut cut = std::mem::take(&mut self.cut);
        cut.clear();
        cut.extend(self.indices.drain(first..));
        let inside = |vertex: &Vertex| toward * (vertex.pos[axis] - at);
        for triangle in cut.as_chunks::<3>().0 {
            let corner = |at: usize| {
                let index = triangle.get(at).and_then(|index| usize::try_from(*index).ok())?;
                self.vertices.get(index).copied()
            };
            let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else { continue };
            let depths = [inside(&a), inside(&b), inside(&c)];
            if depths.iter().all(|depth| *depth >= FEATHER) {
                self.indices.extend_from_slice(triangle);
                continue;
            }
            if depths.iter().all(|depth| *depth <= -FEATHER) {
                continue;
            }
            let kept = Polygon::of([a, b, c]).cut(|vertex| inside(vertex) + FEATHER);
            let solid = kept.cut(|vertex| inside(vertex) - FEATHER);
            let mut fringe = kept.cut(|vertex| FEATHER - inside(vertex));
            for vertex in fringe.corners.iter_mut().take(fringe.count) {
                let cover = ((inside(vertex) + FEATHER) / (2.0 * FEATHER)).clamp(0.0, 1.0);
                vertex.colour = faded(vertex.colour, cover);
            }
            self.fan(&solid);
            self.fan(&fringe);
        }
        cut.clear();
        self.cut = cut;
    }

    /// The triangles of a convex polygon, with corners of their own.
    fn fan(&mut self, polygon: &Polygon) {
        let mut corners = polygon.corners().iter();
        let (Some(hub), Some(second)) = (corners.next(), corners.next()) else { return };
        let hub = self.vertex(hub.pos, hub.colour);
        let mut previous = self.vertex(second.pos, second.colour);
        for corner in corners {
            let next = self.vertex(corner.pos, corner.colour);
            self.triangle(hub, previous, next);
            previous = next;
        }
    }
}

#[cfg(test)]
mod tests;

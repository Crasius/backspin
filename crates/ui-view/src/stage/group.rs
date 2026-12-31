//! A part of a view that turns, grows, moves and fades as one ([`bsp_view::Group`]).
//!
//! egui draws a part first and the finished shapes are put where the group has them: it can move and
//! size a layer, but turns nothing. Where the hand finds what is in it the core knows. One of the
//! app's own controls in it is touched where it would stand by itself.

use std::sync::Arc;

use bsp_view::Group;
use egui::emath::TSTransform;
use egui::epaint::{ClippedShape, Mesh, RectShape, TessellationOptions, Tessellator};
use egui::layers::ShapeIdx;
use egui::{Pos2, Rect, Shape, Ui, Vec2, pos2};

use crate::stage::rect;

/// Draws what `then` draws as `group` has it.
pub(crate) fn draw(ui: &mut Ui, group: &Group, then: impl FnOnce(&mut Ui)) {
    let (clip, opacity, layer) = (ui.clip_rect(), ui.opacity(), ui.layer_id());
    let count = |ui: &Ui| ui.ctx().graphics(|all| all.get(layer).map_or(0, |own| own.next_idx().0));
    let first = count(ui);
    ui.multiply_opacity(group.opacity);
    if let Some(cut) = group.cut {
        ui.shrink_clip_rect(rect(cut));
    }
    if group.opacity <= 0.0 {
        // The keyboard finds one of the app's controls in it, and the pointer finds what it sees.
        ui.set_clip_rect(Rect::NOTHING);
    }
    then(ui);
    ui.set_opacity(opacity);
    ui.set_clip_rect(clip);
    let still = Group { opacity: 1.0, cut: None, ..*group };
    if still.is_none() {
        return;
    }
    let (way, last) = (Way(still, ui.pixels_per_point()), count(ui));
    ui.ctx().graphics_mut(|all| {
        let shapes = all.entry(layer);
        for at in first..last {
            shapes.mutate_shape(ShapeIdx(at), |own| way.put(own, clip));
        }
    });
}

/// Where the group has what is in it, and how many pixels a point has there.
struct Way(Group, f32);

impl Way {
    fn at(&self, own: Pos2) -> Pos2 {
        let own = self.0.at(bsp_view::Pos::new(own.x, own.y));
        pos2(own.x, own.y)
    }

    /// The box around a rect as it is seen.
    fn around(&self, own: Rect) -> Rect {
        let corners = [own.left_top(), own.right_top(), own.right_bottom(), own.left_bottom()];
        Rect::from_points(&corners.map(|own| self.at(own)))
    }

    fn put(&self, own: &mut ClippedShape, clip: Rect) {
        // The edge of what is around it stays where it is.
        if own.clip_rect != clip {
            own.clip_rect = self.around(own.clip_rect).intersect(clip);
        }
        self.shape(&mut own.shape);
    }

    fn all(&self, points: &mut [Pos2]) {
        for own in points {
            *own = self.at(*own);
        }
    }

    /// A picture or an icon as the triangles it is drawn with, still upright.
    fn flat(&self, own: &RectShape) -> Mesh {
        let texture = own.brush.as_ref().map(|brush| brush.fill_texture_id);
        let mut mesh = Mesh::with_texture(texture.unwrap_or_default());
        let options = TessellationOptions::default();
        let mut tessellator = Tessellator::new(self.1, options, [1, 1], Vec::new());
        tessellator.tessellate_rect(own, &mut mesh);
        mesh
    }

    fn shape(&self, own: &mut Shape) {
        let Group { scale, turn, .. } = self.0;
        let turn = turn.to_radians();
        match own {
            Shape::Noop => {}
            Shape::Vec(all) => all.iter_mut().for_each(|own| self.shape(own)),
            Shape::Circle(own) => {
                own.center = self.at(own.center);
                own.radius *= scale;
                own.stroke.width *= scale;
            }
            Shape::Ellipse(own) => {
                own.center = self.at(own.center);
                own.radius *= scale;
                own.stroke.width *= scale;
                own.angle += turn;
            }
            Shape::LineSegment { points, stroke } => {
                self.all(points);
                stroke.width *= scale;
            }
            Shape::Path(own) => {
                self.all(&mut own.points);
                own.stroke.width *= scale;
            }
            // egui turns the edge of a picture and leaves what is in it upright.
            Shape::Rect(picture) if picture.brush.is_some() && turn != 0.0 => {
                let mut turned = Shape::from(self.flat(picture));
                self.shape(&mut turned);
                *own = turned;
            }
            Shape::Rect(own) => {
                let center = self.at(own.rect.center());
                own.rect = Rect::from_center_size(center, own.rect.size() * scale);
                own.corner_radius *= scale;
                own.stroke.width *= scale;
                own.blur_width *= scale;
                own.angle += turn;
            }
            Shape::Text(own) => {
                let at = self.at(own.pos);
                if (scale - 1.0).abs() > f32::EPSILON {
                    own.transform(TSTransform::from_scaling(scale));
                }
                own.pos = at;
                own.angle += turn;
            }
            Shape::Mesh(own) => {
                for own in &mut Arc::make_mut(own).vertices {
                    own.pos = self.at(own.pos);
                }
            }
            Shape::QuadraticBezier(own) => {
                self.all(&mut own.points);
                own.stroke.width *= scale;
            }
            Shape::CubicBezier(own) => {
                self.all(&mut own.points);
                own.stroke.width *= scale;
            }
            // It draws itself, so it is only put where it stands.
            Shape::Callback(own) => own.rect = self.around(own.rect),
            // As upright as egui's clip rects.
            Shape::Clear(own) => *own = self.around(*own),
            Shape::Band(_) => {
                let to = self.at(Pos2::ZERO) - Pos2::ZERO.to_vec2() * scale;
                own.transform(TSTransform::new(Vec2::new(to.x, to.y), scale));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::epaint::{RectShape, TextShape};
    use egui::{Color32, FontId, vec2};

    use super::*;

    #[test]
    fn an_icon_turns_with_what_is_in_it() {
        let way = Way(Group { turn: 90.0, ..Group::of(bsp_view::Pos::new(100.0, 100.0)) }, 1.0);
        let place = Rect::from_center_size(pos2(100.0, 100.0), vec2(20.0, 20.0));
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let icon = RectShape::filled(place, 0, Color32::WHITE);
        let mut own = Shape::Rect(icon.with_texture(egui::TextureId::User(7), whole));
        way.shape(&mut own);
        let Shape::Mesh(mesh) = own else { panic!("it is drawn as triangles") };
        assert_eq!(mesh.texture_id, egui::TextureId::User(7));
        // What was its top left corner is at the top right, by a quarter turn.
        let first = mesh
            .vertices
            .iter()
            .min_by(|one, other| one.uv.to_vec2().length().total_cmp(&other.uv.to_vec2().length()));
        let first = first.expect("it has corners").pos;
        assert!((first - pos2(110.0, 90.0)).length() < 1.5, "{first:?}");
    }

    #[test]
    fn every_kind_of_shape_turns_around_the_middle_of_its_part() {
        let around = bsp_view::Pos::new(100.0, 100.0);
        let way = Way(Group { turn: 90.0, scale: 2.0, ..Group::of(around) }, 1.0);
        let place = Rect::from_min_size(pos2(110.0, 95.0), vec2(20.0, 10.0));
        let mut own = Shape::Rect(RectShape::filled(place, 2.0, Color32::WHITE));
        way.shape(&mut own);
        let Shape::Rect(own) = own else { panic!("it stays a rect") };
        assert!((own.rect.center() - pos2(100.0, 140.0)).length() < 1e-3, "{:?}", own.rect);
        assert_eq!((own.rect.size(), own.corner_radius.nw), (vec2(40.0, 20.0), 4));
        assert!((own.angle - std::f32::consts::FRAC_PI_2).abs() < 1e-6);

        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let galley =
                ui.painter().layout_no_wrap("Ace".into(), FontId::default(), Color32::WHITE);
            let wide = galley.size().x;
            let mut own = Shape::Text(TextShape::new(pos2(110.0, 100.0), galley, Color32::WHITE));
            way.shape(&mut own);
            let Shape::Text(own) = own else { panic!("it stays a text") };
            assert!((own.pos - pos2(100.0, 120.0)).length() < 1e-3, "{:?}", own.pos);
            assert!((own.galley.size().x - 2.0 * wide).abs() < 0.1);
        });
        output.textures_delta.clear();
    }
}

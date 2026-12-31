//! Where the hits landed, as `area`s over a map in a `drawing`, each with a `hint`.
//! `Wheel` zooms at the pointer and `Drag` moves the map. The round replay draws the same map.
#![expect(clippy::cast_precision_loss, reason = "a map has a few hundred points")]

use backspin::prelude::*;

use crate::{BLUE, GOLD, page};

pub const MAP_SIZE: [f32; 2] = [540.0, 300.0];

/// The middle lines of the roads, from the left base to the right one.
const ROADS: [[[f32; 2]; 6]; 4] = [
    [[36.0, 150.0], [104.0, 150.0], [104.0, 46.0], [430.0, 46.0], [430.0, 150.0], [504.0, 150.0]],
    [[36.0, 150.0], [104.0, 150.0], [104.0, 254.0], [430.0, 254.0], [430.0, 150.0], [504.0, 150.0]],
    [
        [104.0, 150.0],
        [171.0, 150.0],
        [222.0, 105.0],
        [321.0, 105.0],
        [365.0, 150.0],
        [430.0, 150.0],
    ],
    [
        [104.0, 150.0],
        [171.0, 150.0],
        [222.0, 195.0],
        [321.0, 195.0],
        [365.0, 150.0],
        [430.0, 150.0],
    ],
];

struct Building {
    corner: [f32; 2],
    size: [f32; 2],
}

const BUILDINGS: [Building; 5] = [
    Building { corner: [18.0, 108.0], size: [55.0, 84.0] },
    Building { corner: [467.0, 108.0], size: [55.0, 84.0] },
    Building { corner: [208.0, 25.0], size: [92.0, 48.0] },
    Building { corner: [250.0, 229.0], size: [82.0, 47.0] },
    Building { corner: [247.0, 104.0], size: [45.0, 93.0] },
];

/// A cell of the map where most hits landed. Around it there are fewer with every step.
struct HotSpot {
    column: i32,
    row: i32,
    hits: i32,
}

const HOT_SPOTS: [HotSpot; 4] = [
    HotSpot { column: 3, row: 4, hits: 10 },
    HotSpot { column: 10, row: 2, hits: 7 },
    HotSpot { column: 14, row: 7, hits: 9 },
    HotSpot { column: 8, row: 6, hits: 6 },
];

/// The part of the map that is seen.
#[derive(Clone)]
pub struct Camera {
    zoom: f32,
    /// Where the map's top left corner stands, left of and above the view's or on it.
    offset: [f32; 2],
}

impl Default for Camera {
    fn default() -> Self {
        Self { zoom: 1.0, offset: [0.0, 0.0] }
    }
}

impl Camera {
    pub fn arena(&self) -> Drawing {
        let [width, height] = MAP_SIZE;
        let mut map = Drawing::new(width, height).rect([0.0, 0.0], MAP_SIZE, 8.0, Color::Surface);
        // Each road twice: a wide line and a narrower one over it leave an edge on both sides.
        for (road_width, color) in [(42.0, Color::Line), (38.0, Color::CONTROL)] {
            for road in ROADS {
                let points = road.map(|point| self.seen_at(point)).to_vec();
                map = map.line(points, road_width * self.zoom, color);
            }
        }
        for Building { corner, size } in BUILDINGS {
            map = map.rect(self.seen_at(corner), self.seen_size(size), 5.0, Color::Line);
        }
        map
    }

    /// Where a point of the map stands in the view.
    fn seen_at(&self, [across, down]: [f32; 2]) -> [f32; 2] {
        let [offset_across, offset_down] = self.offset;
        [across * self.zoom + offset_across, down * self.zoom + offset_down]
    }

    fn seen_size(&self, size: [f32; 2]) -> [f32; 2] {
        size.map(|side| side * self.zoom)
    }

    /// Keeps the map from leaving a gap at the edges of the view.
    fn stay_on_map(&mut self) {
        for (offset, side) in self.offset.iter_mut().zip(MAP_SIZE) {
            *offset = offset.clamp(side * (1.0 - self.zoom), 0.0);
        }
    }
}

/// The arena with the hits of a match. The user can zoom in and move it.
#[component]
pub struct HeatMap {
    camera: State<Camera>,
}

impl Component for HeatMap {
    fn view(&self) -> View {
        let camera = self.camera.get();
        let mut map = drawing(camera.arena());
        for (column, letter) in (0..18).zip('A'..) {
            for row in 0..10 {
                let hits = hits_at(column, row);
                if hits == 0 {
                    continue;
                }
                let unit = if hits == 1 { "hit" } else { "hits" };
                let name = format!("{letter}{} · {hits} {unit}", row + 1);
                let corner = [column as f32 * 30.0 + 1.0, row as f32 * 30.0 + 1.0];
                map = map.area(&name, |area| {
                    area.rect(camera.seen_at(corner), camera.seen_size([28.0, 28.0]))
                        .corners(Corners::Control)
                        .fill(heat_color(hits).faded(0.17 + hits as f32 * 0.052))
                        .hint(&name)
                        .when(Hover, |look| look.edge(2.0, Color::Text))
                });
            }
        }
        let map = map
            .named("Harbour map")
            .width(share(1.0))
            .ratio(1.8)
            .cuts()
            .on(Wheel, Self::zoom_map)
            .on(Drag, Self::drag_map);
        let content = (map, legend(camera.zoom));
        page("Heat map", "Harbour   ·   Scroll to zoom, drag to pan", content)
    }
}

impl HeatMap {
    fn zoom_map(&self, hand: HandAt) {
        let [_, notches_down] = hand.by;
        self.camera.update(|camera| {
            let old_zoom = camera.zoom;
            camera.zoom = (old_zoom - notches_down * 0.25).clamp(1.0, 3.0);
            // What is under the pointer stays there.
            for (offset, pointer) in camera.offset.iter_mut().zip(hand.at) {
                *offset = pointer - (pointer - *offset) * camera.zoom / old_zoom;
            }
            camera.stay_on_map();
        });
    }

    fn drag_map(&self, hand: HandAt) {
        self.camera.update(|camera| {
            for (offset, dragged) in camera.offset.iter_mut().zip(hand.by) {
                *offset += dragged;
            }
            camera.stay_on_map();
        });
    }
}

fn legend(zoom: f32) -> View {
    row((
        label("1–3").ink(heat_color(1)),
        label("4–6").ink(heat_color(4)),
        label("7–10").tone(Tone::Bad),
        small("hits"),
        spacer(),
        small(format!("{:.0}%", zoom * 100.0)),
    ))
    .gap(12.0)
}

fn heat_color(hits: i32) -> Color {
    match hits {
        ..=3 => BLUE,
        4..=6 => GOLD,
        _ => Color::Tone(Tone::Bad),
    }
}

/// The hits in a cell, as the strongest hot spot near it gives them.
fn hits_at(column: i32, row: i32) -> i32 {
    let hits = HOT_SPOTS.map(|spot| {
        let columns_away = column - spot.column;
        let rows_away = row - spot.row;
        spot.hits - columns_away * columns_away - rows_away * rows_away
    });
    hits.into_iter().max().unwrap_or(0).max(0)
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn zoom_at_the_pointer_and_move_the_map() {
        let mut app = TestApp::<MatchDay>::new();
        let mut page = app.page("heat");
        page.hovers("D5 · 10 hits").shot("harbour");
        page.by_hand_at(
            "Harbour map",
            Wheel,
            HandAt { at: [270.0, 150.0], by: [0.0, -2.0], ..Default::default() },
        );
        assert!(page.sees("150%"));
        let before = page.tree().clone();
        page.by_hand_at(
            "Harbour map",
            Drag,
            HandAt { by: [45.0, -20.0], phase: Phase::End, ..Default::default() },
        );
        assert_ne!(&before, page.tree());
        shots(&mut page, "heat");
    }
}

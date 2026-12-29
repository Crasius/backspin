use super::*;

#[derive(Clone)]
pub struct Camera {
    zoom: f32,
    pan: [f32; 2],
}

impl Default for Camera {
    fn default() -> Self {
        Self { zoom: 1.0, pan: [0.0; 2] }
    }
}

impl Camera {
    fn project(&self, x: f32, y: f32) -> [f32; 2] {
        [x * self.zoom + self.pan[0], y * self.zoom + self.pan[1]]
    }

    fn clamp(&mut self) {
        for (offset, edge) in self.pan.iter_mut().zip([540.0, 300.0]) {
            *offset = offset.clamp(edge * (1.0 - self.zoom), 0.0);
        }
    }

    pub fn arena(&self) -> Drawing {
        let mut d = Drawing::new(540.0, 300.0).rect([0.0; 2], [540.0, 300.0], 8.0, Color::Surface);
        let roads = [
            [(36, 150), (104, 150), (104, 46), (430, 46), (430, 150), (504, 150)],
            [(36, 150), (104, 150), (104, 254), (430, 254), (430, 150), (504, 150)],
            [(104, 150), (171, 150), (222, 105), (321, 105), (365, 150), (430, 150)],
            [(104, 150), (171, 150), (222, 195), (321, 195), (365, 150), (430, 150)],
        ];
        for (w, ink) in [(42.0, Color::Line), (38.0, Color::CONTROL)] {
            for road in roads {
                let pts = road.map(|(x, y)| self.project(x as f32, y as f32));
                d = d.line(pts.to_vec(), w * self.zoom, ink);
            }
        }
        for (x, y, w, h) in [
            (18., 108., 55., 84.),
            (467., 108., 55., 84.),
            (208., 25., 92., 48.),
            (250., 229., 82., 47.),
            (247., 104., 45., 93.),
        ] {
            d = d.rect(self.project(x, y), [w * self.zoom, h * self.zoom], 5.0, Color::Line);
        }
        d
    }
}

impl MatchDay {
    pub fn heat(&self) -> View {
        let cam = self.map.get();
        let mut surface = drawing(cam.arena());
        for x in 0..18 {
            for y in 0..10 {
                let hits = [(3, 4, 10), (10, 2, 7), (14, 7, 9), (8, 6, 6)]
                    .map(|(a, b, h)| h - (x - a) * (x - a) - (y - b) * (y - b));
                let count = hits.into_iter().max().unwrap_or_default().max(0);
                if count == 0 {
                    continue;
                }
                let tone = match count {
                    1..=3 => BLUE,
                    4..=6 => GOLD,
                    _ => Color::Tone(Tone::Bad),
                };
                let point = cam.project(x as f32 * 30.0 + 1.0, y as f32 * 30.0 + 1.0);
                let unit = if count == 1 { "hit" } else { "hits" };
                let name = format!("{}{} · {count} {unit}", (b'A' + x as u8) as char, y + 1);
                surface = surface.area(&name, |a| {
                    a.rect(point, [28.0 * cam.zoom; 2])
                        .corners(Corners::Control)
                        .fill(tone.faded(0.17 + count as f32 * 0.052))
                        .hint(&name)
                        .when(Hover, |v| v.edge(2.0, Color::Text))
                });
            }
        }
        let map = surface
            .named("Harbour map")
            .width(share(1.0))
            .ratio(1.8)
            .cuts()
            .on(Wheel, Self::zoom)
            .on(Drag, Self::pan);
        let scale = row((
            label("1–3").ink(BLUE),
            label("4–6").ink(GOLD),
            label("7–10").tone(Tone::Bad),
            small("hits"),
            spacer(),
            small(format!("{:.0}%", cam.zoom * 100.0)),
        ))
        .gap(12.0);
        page("Heat map", "Harbour   ·   Scroll to zoom, drag to pan", (map, scale))
    }

    fn zoom(&self, hand: HandAt) {
        self.map.update(|cam| {
            let old = cam.zoom;
            cam.zoom = (old - hand.by[1] * 0.25).clamp(1.0, 3.0);
            for (offset, at) in cam.pan.iter_mut().zip(hand.at) {
                *offset = at - (at - *offset) * cam.zoom / old;
            }
            cam.clamp();
        });
    }

    fn pan(&self, hand: HandAt) {
        self.map.update(|cam| {
            for (offset, by) in cam.pan.iter_mut().zip(hand.by) {
                *offset += by;
            }
            cam.clamp();
        });
    }
}

#[test]
fn zoom_at_the_pointer_and_move_the_map() {
    let mut app = TestApp::<MatchDay>::new();
    let mut p = app.page("heat");
    p.hovers("D5 · 10 hits").shot("harbour");
    p.by_hand_at(
        "Harbour map",
        Wheel,
        HandAt { at: [270.0, 150.0], by: [0.0, -2.0], ..Default::default() },
    );
    assert!(p.sees("150%"));
    let before = p.tree().clone();
    p.by_hand_at(
        "Harbour map",
        Drag,
        HandAt { by: [45.0, -20.0], phase: Phase::End, ..Default::default() },
    );
    assert_ne!(&before, p.tree());
    shots(&mut p, "heat");
}

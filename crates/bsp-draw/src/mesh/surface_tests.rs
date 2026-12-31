use super::*;
use crate::raster::Canvas;

const RED: Rgba = Rgba([200, 0, 0, 255]);
const GREEN: Rgba = Rgba([20, 180, 90, 255]);
const BLUE: Rgba = Rgba([0, 0, 200, 255]);
const HALF: Rgba = Rgba([90, 120, 30, 128]);
const SIDE: u32 = 240;
const PI: f32 = std::f32::consts::PI;

fn at(x: f32, y: f32) -> Pos {
    Pos::new(x, y)
}

fn own(form: Form, around: Rect, fill: Filled) -> Surface {
    Surface { form, around, fills: vec![fill], line: None, shade: 0.0 }
}

fn laid(own: &Surface, per_point: f32) -> Mesh {
    let mut mesh = Mesh::default();
    surface(&mut mesh, own, (per_point, Rgba([0, 0, 0, 140])), &mut |_, _| {});
    mesh
}

fn drawn(own: &Surface, per_point: f32, side: u32) -> Canvas {
    let mut canvas = Canvas::new(side, side);
    canvas.draw(&laid(own, per_point), [0.0; 2]);
    canvas
}

/// How many pixels of [`HALF`] a canvas has, and the strongest of them.
fn covered(canvas: &Canvas) -> (f32, u8) {
    let alphas = || canvas.pixels().chunks(4).map(|pixel| pixel[3]);
    (alphas().map(|own| f32::from(own) / 128.0).sum(), alphas().max().unwrap_or(0))
}

fn arc(centre: Pos, radius: f32, from: f32, to: f32) -> Vec<Pos> {
    let place = |step: u8| {
        let turn = (from + (to - from) * f32::from(step) / 60.0).to_radians();
        at(centre.x + radius * turn.sin(), centre.y - radius * turn.cos())
    };
    (0..=60).map(place).collect()
}

/// A piece of a ring as the core gives it: out along one edge and back along the other.
fn ring(inner: f32, outer: f32, from: f32, to: f32) -> Form {
    let centre = at(120.0, 120.0);
    let mut all = arc(centre, outer, from, to);
    all.extend(arc(centre, inner, to, from));
    Form::Areas(vec![all])
}

fn around(radius: f32) -> Rect {
    Rect::around(at(120.0, 120.0), bsp_view::Size::square(2.0 * radius))
}

/// Forms of every kind with their area; all of them lie around 120, 120.
fn forms() -> Vec<(&'static str, Form, f32)> {
    let rect = Rect::new(at(20.5, 60.0), at(220.0, 180.25));
    let star = |step: u8| {
        let radius = if step.is_multiple_of(2) { 100.0 } else { 40.0 };
        let turn = (f32::from(step) * 36.0).to_radians();
        at(120.0 + radius * turn.sin(), 120.0 - radius * turn.cos())
    };
    let chart = |step: u8| {
        let high = if step.is_multiple_of(3) { 40.0 } else { 100.0 + f32::from(step % 7) * 9.0 };
        at(20.0 + 5.0 * f32::from(step), high)
    };
    let mut hill: Vec<Pos> = (0..=40).map(chart).collect();
    let under = hill.windows(2).map(|two| 5.0 * (200.0 - f32::midpoint(two[0].y, two[1].y))).sum();
    hill.extend([at(220.0, 200.0), at(20.0, 200.0)]);
    let corners = [0.0, 10.0, 30.0, 60.0];
    let all = 199.5 * 120.25;
    // Of the star ten triangles between a point, a notch and the middle.
    let pointed = 5.0 * 100.0 * 40.0 * 36.0_f32.to_radians().sin();
    vec![
        ("a sharp rect", Form::Rect { rect, corners: [0.0; 4] }, all),
        ("a rect", Form::Rect { rect, corners }, all - (1.0 - PI / 4.0) * 4_600.0),
        ("a circle", Form::Circle { center: at(120.0, 120.0), radius: 90.0 }, PI * 8_100.0),
        ("a star", Form::Areas(vec![(0..10).map(star).collect()]), pointed),
        ("a hill", Form::Areas(vec![hill]), under),
        ("a slice", ring(0.0, 100.0, 30.0, 100.0), PI * 10_000.0 * 70.0 / 360.0),
        ("a piece of a ring", ring(60.0, 100.0, 200.0, 500.0), PI * 6_400.0 * 300.0 / 360.0),
        ("a whole ring", ring(60.0, 100.0, 0.0, 360.0), PI * 6_400.0),
    ]
}

/// The three gradients in one colour that is seen through: where two triangles lay over each other
/// or left a gap, a pixel would differ. Its stops differ by one step no one sees, so it is cut as
/// any other is.
fn even() -> [Filled; 3] {
    let near = Rgba([91, 120, 30, 128]);
    let all = || vec![(0.0, HALF), (0.3, near), (0.3, HALF), (0.6, near), (1.0, HALF)];
    [
        Filled::Along { angle: 33.0, stops: all() },
        Filled::Around { at: [0.4, 0.45], reach: 0.7, stops: all() },
        Filled::Turning { at: [0.55, 0.5], stops: all() },
    ]
}

#[test]
fn every_form_covers_its_area_and_no_pixel_twice_or_not_at_all() {
    for (name, form, area) in forms() {
        let whole = drawn(&own(form.clone(), around(100.0), Filled::Color(HALF)), 1.0, SIDE);
        let (count, most) = covered(&whole);
        assert!((count - area).abs() < area * 0.004 + 30.0, "{name}: {count} of {area}");
        assert_eq!(most, 128, "{name}: nothing lies over itself");
        for fill in even() {
            let cut = drawn(&own(form.clone(), around(100.0), fill.clone()), 1.0, SIDE);
            let pixels = whole.pixels().chunks(4).zip(cut.pixels().chunks(4));
            for (at, (flat, cut)) in pixels.enumerate() {
                let place = (at % SIDE as usize, at / SIDE as usize);
                let off = flat.iter().zip(cut).map(|(own, cut)| own.abs_diff(*cut)).max();
                assert!(off <= Some(2), "{name} at {place:?}: {flat:?}, {cut:?} in {fill:?}");
            }
        }
    }
}

/// What a gradient is at a place, by its own words.
fn wanted(fill: &Filled, around: Rect, [x, y]: [f32; 2]) -> Option<Rgba> {
    let size = around.size();
    let from =
        |at: &[f32; 2]| [x - around.min.x - at[0] * size.x, y - around.min.y - at[1] * size.y];
    let (share, stops) = match fill {
        Filled::Along { angle, stops } => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let long = (size.x * cos).abs() + (size.y * sin).abs();
            let [x, y] = from(&[0.5; 2]);
            ((x * cos + y * sin) / long + 0.5, stops)
        }
        Filled::Around { at, reach, stops } => {
            let [x, y] = from(at);
            (x.hypot(y) / (reach * size.x.max(size.y)), stops)
        }
        Filled::Turning { at, stops } => {
            let [x, y] = from(at);
            // Around the point itself every colour is.
            if x.hypot(y) < 6.0 {
                return None;
            }
            (x.atan2(-y).rem_euclid(2.0 * PI) / (2.0 * PI), stops)
        }
        _ => return None,
    };
    let after = stops.iter().position(|own| own.0 > share);
    Some(match after {
        Some(0) => stops[0].1,
        Some(at) => {
            let ((from, one), (to, two)) = (stops[at - 1], stops[at]);
            one.toward(two, (share - from) / (to - from))
        }
        None => stops[stops.len() - 1].1,
    })
}

/// A form of [`forms`] in all of a room of 360 points.
fn large(form: &Form, room: Rect) -> Form {
    let place = |own: &Pos| at((own.x - 20.0) * 1.8, (own.y - 20.0) * 1.8);
    match form {
        Form::Rect { corners, .. } => Form::Rect { rect: room, corners: *corners },
        Form::Circle { .. } => Form::Circle { center: room.center(), radius: 180.0 },
        Form::Areas(all) => {
            Form::Areas(all.iter().map(|own| own.iter().map(place).collect()).collect())
        }
        Form::Open => Form::Open,
    }
}

#[test]
fn a_gradient_is_the_colour_it_says_at_every_pixel_without_bands() {
    let all = || vec![(0.1, RED), (0.5, GREEN), (1.0, BLUE)];
    let fills = [
        Filled::Along { angle: 90.0, stops: all() },
        Filled::Along { angle: 215.0, stops: all() },
        Filled::Around { at: [0.5; 2], reach: 0.5, stops: all() },
        Filled::Around { at: [0.1, 0.0], reach: 1.2, stops: all() },
        Filled::Turning { at: [0.5; 2], stops: vec![(0.0, RED), (0.4, GREEN), (1.0, BLUE)] },
    ];
    // As high as the largest picture is.
    let (side, room) = (1_440, Rect::new(at(0.0, 0.0), at(360.0, 360.0)));
    for (name, form, _) in forms().into_iter().skip(1) {
        for fill in &fills {
            let canvas = drawn(&own(large(&form, room), room, fill.clone()), 4.0, side);
            let (mut worst, mut seen) = ((0, [0; 2]), 0);
            for (x, y) in
                (0..side).step_by(11).flat_map(|y| (0..side).step_by(7).map(move |x| (x, y)))
            {
                #[expect(clippy::cast_precision_loss, reason = "a pixel's place")]
                let place = [x as f32 + 0.5, y as f32 + 0.5].map(|own| own / 4.0);
                let pixel = canvas.pixel(x, y);
                if let Some(Rgba(wanted)) = wanted(fill, room, place).filter(|_| pixel[3] == 255) {
                    seen += 1;
                    let off = pixel.iter().zip(wanted).map(|(own, to)| own.abs_diff(to)).max();
                    worst = worst.max((off.unwrap_or(0), [x, y]));
                }
            }
            assert!(seen > 2_000 && worst.0 <= 4, "{name} is {worst:?} off in {fill:?} of {seen}");
        }
    }
}

/// Regression: a picture ends at whole pixels, a dark gradient over it between two, and the last row of the
/// picture stood under the gradient as a light line.
#[test]
fn a_sharp_rect_between_two_pixels_ends_at_a_whole_one() {
    let rect = Rect::new(at(10.25, 20.25), at(40.25, 50.25));
    let canvas =
        drawn(&own(Form::Rect { rect, corners: [0.0; 4] }, rect, Filled::Color(HALF)), 2.0, SIDE);
    let is_whole = canvas.pixels().chunks(4).all(|pixel| matches!(pixel[3], 0 | 128));
    assert!(is_whole && (covered(&canvas).0 - 3_600.0).abs() < 1.0, "{:?}", covered(&canvas));
}

#[test]
fn a_rounded_rect_with_three_stops_is_a_few_hundred_triangles() {
    let rect = Rect::new(at(0.0, 0.0), at(400.0, 200.0));
    let all = || vec![(0.0, RED), (0.5, HALF), (1.0, BLUE)];
    let fills = [
        (Filled::Along { angle: 30.0, stops: all() }, 300),
        (Filled::Around { at: [0.3, 0.2], reach: 1.0, stops: all() }, 800),
        (Filled::Turning { at: [0.5; 2], stops: all() }, 1_000),
    ];
    for (fill, most) in fills {
        let own = own(Form::Rect { rect, corners: [16.0; 4] }, rect, fill);
        let count = laid(&own, 1.0).indices.len() / 3;
        assert!(count < most, "{count} triangles of {:?}", own.fills);
    }
}

#[test]
fn the_line_of_a_rect_stands_inside_its_edges_each_as_thick_as_it_says() {
    let rect = Rect::new(at(20.0, 20.0), at(220.0, 120.0));
    // The straight parts, and the corners as pieces of a ring.
    let ring = 440.0 * 6.0 + PI * (20.0 * 20.0 - 14.0 * 14.0);
    let cases = [
        ([1.0; 4], 0.0, 596.0),
        ([6.0; 4], 20.0, ring),
        ([3.0, 0.0, 0.0, 0.0], 0.0, 600.0),
        ([0.0, 0.0, 0.0, 8.0], 0.0, 800.0),
        ([2.0, 4.0, 6.0, 8.0], 0.0, 200.0 * 100.0 - 188.0 * 92.0),
        ([4.0, 0.0, 10.0, 0.0], 0.0, 2_800.0),
        // A key: both edges of its thin sides are soft, and once ran into each other.
        ([1.0, 1.0, 2.0, 1.0], 4.0, 786.0),
        ([1.0, 2.0, 0.0, 0.0], 0.0, 398.0),
        ([60.0; 4], 0.0, 20_000.0),
    ];
    for (width, corner, area) in cases {
        let form = Form::Rect { rect, corners: [corner; 4] };
        let line = Some(Along::Sides { width, color: HALF });
        let own = Surface { form, around: rect, fills: Vec::new(), line, shade: 0.0 };
        let canvas = drawn(&own, 1.0, SIDE);
        let (count, most) = covered(&canvas);
        assert!((count - area).abs() < area * 0.02 + 6.0, "{width:?}: {count} of {area}");
        assert_eq!(most, 128, "{width:?}");
        assert_eq!(canvas.pixel(120, 60)[3] > 0, width[0] > 50.0, "{width:?}");
    }
}

#[test]
fn a_line_is_as_thick_everywhere_and_lies_nowhere_over_itself() {
    let zigzag = vec![at(30.0, 40.0), at(110.0, 40.0), at(60.0, 120.0), at(200.0, 150.0)];
    let apart = |two: &[Pos]| (two[1].x - two[0].x).hypot(two[1].y - two[0].y);
    let long: f32 = zigzag.windows(2).map(apart).sum();
    let (hoop, round) = (arc(at(120.0, 120.0), 80.0, 0.0, 360.0), 2.0 * PI * 80.0);
    let cases = [
        ("a zigzag", zigzag.clone(), 12.0, false, long * 12.0),
        ("a round zigzag", zigzag, 12.0, true, long * 12.0 + PI * 36.0),
        ("a hoop", hoop.clone(), 10.0, false, round * 10.0),
        ("a thin hoop", hoop, 0.5, false, round * 0.5),
        ("a dot", vec![at(50.0, 50.0); 2], 20.0, true, PI * 100.0),
        ("nothing", vec![at(50.0, 50.0)], 20.0, false, 0.0),
    ];
    for (name, line, width, is_round, area) in cases {
        let own = Surface {
            form: Form::Open,
            around: around(120.0),
            fills: vec![Filled::Color(RED)],
            line: Some(Along::Lines { lines: vec![line], width, is_round, color: HALF }),
            shade: 2.0,
        };
        let (count, most) = covered(&drawn(&own, 1.0, SIDE));
        assert!((count - area).abs() < area * 0.03 + 1.0, "{name}: {count} of {area}");
        assert!(most <= 128, "{name}: {most}");
    }
}

#[test]
fn a_shade_is_as_strong_and_as_soft_as_the_apps_popups_have_it() {
    let rect = Rect::new(at(60.0, 40.0), at(180.0, 160.0));
    let forms = [
        Form::Rect { rect, corners: [0.0; 4] },
        // The same as an area: its shade comes from the grid.
        Form::Areas(vec![vec![rect.min, at(180.0, 40.0), rect.max, at(60.0, 160.0)]]),
    ];
    for form in forms {
        let shaded = |shade| {
            let form = form.clone();
            let own = Surface { form, around: rect, fills: Vec::new(), line: None, shade };
            drawn(&own, 1.0, SIDE)
        };
        let is = |canvas: &Canvas, all: &[(u32, u8)]| {
            for (y, wanted) in all {
                let own = canvas.pixel(120, *y)[3];
                assert!(own.abs_diff(*wanted) <= 8, "{own} at {y}, not {wanted}");
            }
        };
        assert_eq!(covered(&shaded(0.0)).1, 0);
        // Its edge is 12 points further down, half as strong there, and 32 points soft.
        is(&shaded(2.0), &[(100, 140), (172, 70), (164, 105), (180, 35), (189, 0), (35, 0)]);
        is(&shaded(1.0), &[(100, 140), (164, 70), (159, 128), (171, 0)]);
        is(&shaded(0.5), &[(100, 70)]);
    }
    // The hole of a ring is lighter than the ring.
    let ring = own(ring(60.0, 100.0, 0.0, 360.0), around(100.0), Filled::Color(Rgba::CLEAR));
    let shade = drawn(&Surface { shade: 2.0, ..ring }, 1.0, SIDE);
    assert_eq!(shade.pixel(120, 130)[3], 0);
    assert!(shade.pixel(40, 132)[3] > 120);
}

#[test]
fn a_picture_comes_between_the_grounds_and_keeps_its_focus() {
    let rect = Rect::new(at(0.0, 0.0), at(100.0, 50.0));
    let picture = Picture::Asset("a.png".to_owned());
    let fill = Filled::Picture { picture, fit: Fit::Cover, focus: [0.9, 0.5], opacity: 0.5 };
    let own = Surface {
        fills: vec![Filled::Color(RED), fill, Filled::Color(BLUE)],
        ..own(Form::Rect { rect, corners: [8.0; 4] }, rect, Filled::Color(RED))
    };
    let (mut mesh, mut count) = (Mesh::default(), 0);
    surface(&mut mesh, &own, (2.0, Rgba::CLEAR), &mut |before, mut own| {
        count += 1;
        assert!(before.vertices.iter().all(|vertex| vertex.colour[..3] == [200, 0, 0]));
        before.clear();
        assert_eq!(own.around, Rect::new(at(0.0, 0.0), at(200.0, 100.0)));
        assert_eq!(own.mesh.vertices.iter().map(|vertex| vertex.colour[3]).max(), Some(128));
        // The room is twice as wide as it is high.
        let cases = [
            (Fit::Cover, [400.0, 100.0], [[0.5, 0.0], [1.0, 1.0]]),
            (Fit::Cover, [100.0, 100.0], [[0.0, 0.25], [1.0, 0.75]]),
            (Fit::Whole, [100.0, 100.0], [[-0.5, 0.0], [1.5, 1.0]]),
            (Fit::Stretch, [400.0, 100.0], [[0.0, 0.0], [1.0, 1.0]]),
            (Fit::Cover, [0.0, 100.0], [[0.0, 0.0], [1.0, 1.0]]),
        ];
        for (fit, size, wanted) in cases {
            own.fit = fit;
            let shares = own.shares(size);
            let is_it = |(own, to): (&f32, &f32)| (own - to).abs() < 1e-4;
            let same = shares.iter().flatten().zip(wanted.iter().flatten()).all(is_it);
            assert!(same, "{fit:?} of {size:?} is {shares:?}");
        }
    });
    assert_eq!(count, 1);
    assert!(mesh.vertices.iter().all(|vertex| vertex.colour[..3] == [0, 0, 200]));
}

#[test]
fn what_is_no_form_or_no_number_draws_nothing_and_breaks_nothing() {
    let (none, rect) = (f32::NAN, Rect::new(at(0.0, 0.0), at(50.0, 50.0)));
    let forms = [
        Form::Rect { rect: Rect::new(at(none, 0.0), at(5.0, 5.0)), corners: [none; 4] },
        Form::Rect { rect: Rect::new(at(9.0, 9.0), at(5.0, 5.0)), corners: [3.0; 4] },
        Form::Circle { center: at(5.0, 5.0), radius: none },
        Form::Circle { center: at(5.0, 5.0), radius: -4.0 },
        Form::Areas(vec![vec![], vec![at(1.0, 1.0); 5], vec![at(none, 1.0), at(2.0, 2.0)]]),
        Form::Areas(vec![vec![at(0.0, 0.0), at(9.0, 0.0), at(18.0, 0.0)]]),
        Form::Open,
        Form::Rect { rect, corners: [none; 4] },
    ];
    let all = |own: f32| vec![(none, RED), (own, RED), (0.2, BLUE), (f32::INFINITY, RED)];
    for form in forms {
        let own = Surface {
            form,
            around: rect,
            fills: vec![
                Filled::Along { angle: none, stops: all(0.4) },
                Filled::Around { at: [none; 2], reach: none, stops: all(0.1) },
                Filled::Turning { at: [0.5; 2], stops: all(-4.0) },
                Filled::Turning { at: [0.5; 2], stops: Vec::new() },
            ],
            line: Some(Along::Sides { width: [none, 2.0, -1.0, 0.0], color: RED }),
            shade: 1.5,
        };
        for vertex in laid(&own, 1.0).vertices {
            assert!(vertex.pos.iter().all(|own| own.is_finite()), "{:?}", own.form);
        }
    }
    // One that crosses itself is filled somehow, and it ends.
    let bow = vec![at(0.0, 0.0), at(50.0, 50.0), at(50.0, 0.0), at(0.0, 50.0), at(25.0, 90.0)];
    let bow = own(Form::Areas(vec![bow]), rect, Filled::Color(RED));
    assert_ne!(laid(&bow, 1.0).indices, [] as [u32; 0]);
}

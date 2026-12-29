use super::*;

const GAMES: [(&str, u8, &str, u8, &str); 3] = [
    ("Tide", 2, "Moss", 1, "Summit"),
    ("Vale", 0, "Kiln", 2, "Reservoir"),
    ("Tide", 2, "Kiln", 0, "Harbour"),
];

impl MatchDay {
    pub fn bracket(&self) -> View {
        let mut d = Drawing::new(500.0, 278.0);
        for (x, title) in [(12.0, "Semi-finals"), (200.0, "Final"), (386.0, "Winner")] {
            d = d.text([x, 8.0], title, 15.0, Color::Muted);
        }
        let selection = self.fixture.get();
        let pinned = |team| selection.is_some_and(|(_, name)| name == team);
        let pointer = pointer("cup");
        let over = |x: f32, y: f32, w: f32| {
            pointer.x().between(x / 500.0, (x + w) / 500.0)
                & pointer.y().between(y / 278.0, (y + 38.0) / 278.0)
        };
        let tide = over(12.0, 44.0, 134.0) | over(200.0, 110.0, 134.0) | over(386.0, 129.0, 104.0);
        let kiln = over(12.0, 214.0, 134.0) | over(200.0, 148.0, 134.0);
        let mut tree = drawing(d).group("cup");
        for (key, points, lit) in [
            ("upper", [[146., 63.], [173., 63.], [173., 129.], [200., 129.]], tide.clone()),
            ("lower", [[146., 233.], [173., 233.], [173., 167.], [200., 167.]], kiln.clone()),
            ("champion", [[334., 129.], [360., 129.], [360., 148.], [386., 148.]], tide.clone()),
        ] {
            tree = tree.area(key, |v| {
                v.path(path(points[0]).lines(points[1..].iter().copied()))
                    .edge(2.0, Color::Line)
                    .when(pinned(if key == "lower" { "Kiln" } else { "Tide" }), |v| {
                        v.edge(2.5, BLUE)
                    })
                    .when(lit, |v| v.edge(3.0, BLUE))
            });
        }
        for (i, (x, y)) in
            [(12., 44.), (12., 176.), (200., 110.), (386., 129.)].into_iter().enumerate()
        {
            let (a, b, c, d, arena) = GAMES[i.min(2)];
            let w = if i == 3 { 104.0 } else { 134.0 };
            for (side, (name, score)) in
                [(a, b), (c, d)].into_iter().enumerate().take(if i == 3 { 1 } else { 2 })
            {
                let y = y + 38.0 * side as f32;
                let lit = match name {
                    "Tide" => tide.clone(),
                    "Kiln" => kiln.clone(),
                    _ => over(x, y, w),
                };
                let mut words =
                    Drawing::default().text([x + 10.0, y + 8.0], name, 18.0, Color::Text);
                if i < 3 {
                    words = words.text([x + 105., y + 8.], score.to_string(), 18.0, Color::Muted);
                }
                let id = format!("{arena} {name} {i}");
                tree = tree.area(&id, |v| {
                    v.rect([x, y], [w, 38.0])
                        .fill(Color::Surface)
                        .corners(Corners::Control)
                        .draws(words)
                        .named(&id)
                        .when(pinned(name), |v| v.fill(BLUE.faded(0.14)))
                        .when(lit, |v| v.fill(BLUE.faded(0.18)).edge(1.5, BLUE))
                        .on_click(Self::show_match.with((i.min(2), name)))
                });
            }
        }
        let panel = selection.map(|(i, _)| {
            let (a, b, c, d, map) = GAMES[i];
            card((
                row((heading(map), spacer(), button("Close").quiet().on_click(Self::close_match))),
                label(format!("{a}   {b} – {d}   {c}")),
                small("Best of three").muted(),
            ))
        });
        page(
            "Winter Cup",
            "Hover a team to trace its run. Select a match for the result.",
            (tree.ratio(500.0 / 278.0).width(share(1.0)).max_width(850.0), panel),
        )
        .max_width(882.)
    }

    fn show_match(&self, choice: (usize, &'static str)) {
        self.fixture.set(Some(choice));
    }
    fn close_match(&self) {
        self.fixture.set(None);
    }
}

#[test]
fn follow_the_winner_and_open_the_final() {
    let mut app = TestApp::<MatchDay>::new();
    let mut p = app.page("bracket");
    p.hovers("Harbour Tide 2").shot("cup-hover");
    p.by_hand("Harbour Tide 2", Click);
    assert!(p.sees("Tide   2 – 0   Kiln"));
    shots(&mut p, "cup");
    p.click("Close");
    assert!(!p.sees("Best of three"));
}

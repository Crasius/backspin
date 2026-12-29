use backspin::prelude::*;

use crate::Workbench;

impl Workbench {
    pub fn welcome_page(&self) -> View {
        let step = self.welcome_step.get();
        let waiting = self.welcome_waiting.get();
        let pulse = clock("welcome-pulse", secs(3)).repeats();

        let hero_art = drawing(
            Drawing::new(560.0, 148.0)
                .rect([0.0, 0.0], [560.0, 148.0], 10.0, Color::Rgba(0, 0, 0, 0))
                .line(
                    vec![
                        [0.0, 126.0],
                        [110.0, 100.0],
                        [210.0, 108.0],
                        [320.0, 52.0],
                        [430.0, 66.0],
                        [560.0, 22.0],
                    ],
                    2.5,
                    Color::ON_PICTURE.faded(0.32),
                )
                .circle([320.0, 52.0], 5.0, Color::ON_PICTURE.faded(0.45))
                .circle([430.0, 66.0], 4.0, Color::ON_PICTURE.faded(0.35)),
        )
        .spread_out()
        .width(share(1.0))
        .height(148.0);

        let beacon = column(())
            .size(14.0)
            .corners(Corners::Round)
            .fill(Color::ON_PICTURE)
            .opacity(pulse.along([(0.0, 0.35), (0.5, 1.0), (1.0, 0.35)]))
            .scale(pulse.along([(0.0, 0.85), (0.5, 1.15), (1.0, 0.85)]))
            .when(LessMotion, |own| own.opacity(0.9).scale(1.0));

        let hero = stack((
            column(())
                .width(share(1.0))
                .height(148.0)
                .fill(Fill::along(
                    135.0,
                    [
                        (0.0, Color::Rgba(37, 99, 235, 220)),
                        (0.55, Color::Rgba(14, 116, 144, 215)),
                        (1.0, Color::Rgba(15, 23, 42, 235)),
                    ],
                )),
            hero_art,
            column((
                row((beacon, small("Instant replay ready").ink(Color::ON_PICTURE)))
                    .gap(Space::Small)
                    .align(Align::Center),
                heading("Capture every highlight").ink(Color::ON_PICTURE),
                small("Zero game hooks. GPU encoding with minimal frame impact.")
                    .ink(Color::ON_PICTURE.faded(0.82)),
            ))
            .gap(6.0)
            .pad(Space::Large)
            .at(0.0, 1.0),
        ))
        .height(148.0)
        .corners(Corners::Card)
        .cuts()
        .appears_after(0, 180, |own| own.opacity(0.0).shift(0.0, 10.0))
        .when(LessMotion, |own| own.opacity(1.0));

        let choices = kit::tiles(
            &self.welcome_preset,
            [
                kit::tile("Balanced")
                    .line("1080p 60 fps · 2 min lookback")
                    .icon(Icon::GAUGE),
                kit::tile("Crisp 60 fps")
                    .line("1440p 60 fps · higher bitrate")
                    .icon(Icon::FILM_STRIP),
                kit::tile("Light on disk")
                    .line("1080p 30 fps · compact clips")
                    .icon(Icon::HARD_DRIVES),
            ],
        )
        .appears_after(90, 180, |own| own.opacity(0.0).shift(0.0, 10.0));

        let primary_label = if waiting {
            "Checking encoder..."
        } else if step < 2 {
            "Continue"
        } else {
            "Start recording"
        };

        let footer = row((
            (step > 0).then(|| button("Back").quiet().on_click(Self::welcome_back)),
            spacer(),
            small(format!("Step {} of 3", step + 1)).muted().number(),
            button(primary_label)
                .primary()
                .busy(waiting)
                .room_for(["Continue", "Checking encoder...", "Start recording"])
                .on_click(Self::welcome_next),
        ))
        .gap(Space::Medium)
        .align(Align::Center)
        .appears_after(160, 180, |own| own.opacity(0.0).shift(0.0, 8.0));

        let card_body = card((
            column((
                kit::steps(["Capture", "Quality", "Ready"], step),
                progress((step + 1) as f32 / 3.0),
            ))
            .gap(Space::Small),
            hero,
            column((
                heading("Choose your starting profile"),
                small("You can change bitrate, audio tracks and hotkeys per game later.").muted(),
                choices,
            ))
            .gap(Space::Small),
            divider(),
            footer,
        ))
        .gap(Space::Medium)
        .max_width(760.0)
        .width(share(1.0))
        .stands(Align::Center);

        scroll(column(card_body).pad(Space::Large).align(Align::Center))
    }

    fn welcome_back(&self) {
        self.welcome_waiting.set(false);
        self.welcome_step.update(|s| *s = s.saturating_sub(1));
    }

    fn welcome_next(&self) {
        if self.welcome_waiting.get() {
            self.welcome_waiting.set(false);
            self.welcome_step.update(|s| *s = (*s + 1).min(2));
        } else {
            self.welcome_waiting.set(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use backspin::test::TestApp;

    use crate::Workbench;

    #[test]
    fn welcome_steps_tiles_and_waiting_button() {
        let mut app = TestApp::<Workbench>::new();
        let mut page = app.page("welcome");
        assert!(page.sees("Step 1 of 3"));
        page.shot("welcome");
        page.sized(380.0, 760.0).shot("welcome-narrow");

        page.sized(1100.0, 760.0);
        page.click("Crisp 60 fps");
        page.click("Continue");
        assert!(page.sees("Checking encoder..."));
        page.shot("welcome-waiting");

        page.click("Checking encoder...");
        assert!(page.sees("Step 2 of 3"));
    }
}

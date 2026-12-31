//! The first card a new user sees: three steps, a picture that moves and tiles to choose from.
//! Shows the kit's `steps` and `tiles`, `clock`, `appears_after` and a `busy` button.
#![expect(clippy::cast_precision_loss, reason = "there are three steps")]

use backspin::prelude::*;

const STEPS: [&str; 3] = ["Capture", "Quality", "Ready"];
const LAST_STEP: usize = STEPS.len() - 1;
const HERO_HEIGHT: f32 = 148.0;

/// The steps a new user walks through.
#[component]
pub struct Welcome {
    step: State<usize>,
    profile: State<usize>,
    is_checking: State<bool>,
}

impl Component for Welcome {
    fn view(&self) -> View {
        let step = self.step.get();
        let steps =
            column((kit::steps(STEPS, step), progress((step + 1) as f32 / STEPS.len() as f32)))
                .gap(Space::Small);
        let profile = column((
            heading("Choose your starting profile"),
            small("You can change bitrate, audio tracks and hotkeys per game later.").muted(),
            self.profile_tiles(),
        ))
        .gap(Space::Small);
        let welcome_card = card((steps, hero(), profile, divider(), self.footer()))
            .gap(Space::Medium)
            .max_width(760.0)
            .width(share(1.0))
            .stands(Align::Center);
        scroll(column(welcome_card).pad(Space::Large).align(Align::Center))
    }
}

impl Welcome {
    fn profile_tiles(&self) -> View {
        let balanced =
            kit::tile("Balanced").line("1080p 60 fps · 2 min lookback").icon(Icon::GAUGE);
        let crisp =
            kit::tile("Crisp 60 fps").line("1440p 60 fps · higher bitrate").icon(Icon::FILM_STRIP);
        let light =
            kit::tile("Light on disk").line("1080p 30 fps · compact clips").icon(Icon::HARD_DRIVES);
        kit::tiles(&self.profile, [balanced, crisp, light])
            .appears_after(90, 180, |look| look.opacity(0.0).shift(0.0, 10.0))
    }

    /// Back, where the user is, and on. The button waits while the encoder is checked.
    fn footer(&self) -> View {
        let step = self.step.get();
        let is_checking = self.is_checking.get();
        let next_label = if is_checking {
            "Checking encoder..."
        } else if step < LAST_STEP {
            "Continue"
        } else {
            "Start recording"
        };
        let back = (step > 0).then(|| button("Back").quiet().on_click(Self::go_back));
        let position = format!("Step {} of {}", step + 1, STEPS.len());
        let next = button(next_label)
            .primary()
            .busy(is_checking)
            .room_for(["Continue", "Checking encoder...", "Start recording"])
            .on_click(Self::check_or_go_on);
        row((back, spacer(), small(position).muted().number(), next))
            .gap(Space::Medium)
            .align(Align::Center)
            .appears_after(160, 180, |look| look.opacity(0.0).shift(0.0, 8.0))
    }

    fn go_back(&self) {
        self.is_checking.set(false);
        self.step.update(|step| *step = step.saturating_sub(1));
    }

    /// The first click starts the check, the second one stands for its end and goes on.
    fn check_or_go_on(&self) {
        let is_check_over = self.is_checking.get();
        self.is_checking.set(!is_check_over);
        if is_check_over {
            self.step.update(|step| *step = (*step + 1).min(LAST_STEP));
        }
    }
}

/// The picture of the card: what the app does, over a line that climbs.
fn hero() -> View {
    let ground = Fill::along(
        135.0,
        [
            (0.0, Color::Rgba(37, 99, 235, 220)),
            (0.55, Color::Rgba(14, 116, 144, 215)),
            (1.0, Color::Rgba(15, 23, 42, 235)),
        ],
    );
    let ready_line = row((beacon(), small("Instant replay ready").ink(Color::ON_PICTURE)))
        .gap(Space::Small)
        .align(Align::Center);
    let promise = small("Zero game hooks. GPU encoding with minimal frame impact.")
        .ink(Color::ON_PICTURE.faded(0.82));
    let words =
        column((ready_line, heading("Capture every highlight").ink(Color::ON_PICTURE), promise))
            .gap(6.0)
            .pad(Space::Large)
            .at(0.0, 1.0);
    stack((column(()).width(share(1.0)).height(HERO_HEIGHT).fill(ground), climbing_line(), words))
        .height(HERO_HEIGHT)
        .corners(Corners::Card)
        .cuts()
        .appears_after(0, 180, |look| look.opacity(0.0).shift(0.0, 10.0))
        .when(LessMotion, |look| look.opacity(1.0))
}

/// A line that climbs, with two moments on it.
fn climbing_line() -> View {
    let points = vec![
        [0.0, 126.0],
        [110.0, 100.0],
        [210.0, 108.0],
        [320.0, 52.0],
        [430.0, 66.0],
        [560.0, 22.0],
    ];
    let line = Drawing::new(560.0, HERO_HEIGHT)
        .rect([0.0, 0.0], [560.0, HERO_HEIGHT], 10.0, Color::Rgba(0, 0, 0, 0))
        .line(points, 2.5, Color::ON_PICTURE.faded(0.32))
        .circle([320.0, 52.0], 5.0, Color::ON_PICTURE.faded(0.45))
        .circle([430.0, 66.0], 4.0, Color::ON_PICTURE.faded(0.35));
    drawing(line).spread_out().width(share(1.0)).height(HERO_HEIGHT)
}

/// A dot that breathes, and stands still for who asked for less motion.
fn beacon() -> View {
    let pulse = clock("welcome-pulse", secs(3)).repeats();
    column(())
        .size(14.0)
        .corners(Corners::Round)
        .fill(Color::ON_PICTURE)
        .opacity(pulse.along([(0.0, 0.35), (0.5, 1.0), (1.0, 0.35)]))
        .scale(pulse.along([(0.0, 0.85), (0.5, 1.15), (1.0, 0.85)]))
        .when(LessMotion, |look| look.opacity(0.9).scale(1.0))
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

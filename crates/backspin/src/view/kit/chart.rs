use backspin_contract::drawing::{Color, Drawing};
use backspin_contract::view::{Align, Corners, Space, Tone};

use super::spark::{ends, line, place, shade, under};
use crate::component::{Component, Output, component};
use crate::view::{
    Alive, Children, Click, FocusWithin, Hover, Painted, Pointer, Read, View, column, drawing,
    pointer, row, share, small, spacer, stack, text, within,
};

/// Lines over the same steps, as wide as its room. The pointer and the arrows go from step to step,
/// and a tip says what each line has there.
///
/// ```ignore
/// chart("Kills and deaths")
///     .names(["Mon", "Tue", "Wed"])
///     .line("Kills", [14.0, 9.0, 21.0])
///     .line("Deaths", [8.0, 11.0, 6.0])
/// ```
#[track_caller]
pub fn chart(name: impl Into<String>) -> Chart {
    Chart::new(name)
}

/// See [`chart`].
#[component]
#[must_use = "it is a view once it stands in one"]
pub struct Chart {
    name: String,
    /// What the steps are called: the days, the rounds.
    #[default]
    names: Vec<String>,
    /// [`Chart::line`] adds one.
    #[doc(hidden)]
    #[default]
    lines: Vec<Line>,
    /// The height of the lines, in points.
    #[default(160.0)]
    height: f32,
    /// A click on a step, or Enter on the one the arrows went to: `Self::jump` gets its number.
    on_pick: Output<usize>,
}

#[derive(Clone)]
pub struct Line {
    name: String,
    points: Vec<f32>,
    color: Color,
}

/// What the lines have that say no colour.
const COLORS: [Tone; 4] = [Tone::Accent, Tone::Good, Tone::Warning, Tone::Bad];
/// The most places the pointer goes to.
const STEPS: usize = 1_000;
/// The dot on a line.
const DOT: f32 = 9.0;

impl Chart {
    pub fn line(self, name: impl Into<String>, points: impl IntoIterator<Item = f32>) -> Self {
        let color = COLORS[self.lines.len() % COLORS.len()];
        self.line_in(color, name, points)
    }

    /// A line in a colour of its own.
    pub fn line_in(
        mut self,
        color: impl Into<Color>,
        name: impl Into<String>,
        points: impl IntoIterator<Item = f32>,
    ) -> Self {
        let points = points.into_iter().collect();
        self.lines.push(Line { name: name.into(), points, color: color.into() });
        self
    }

    /// The user clicked where the pointer stops for the so many-th time.
    fn pick(&self, stop: usize) {
        if let Some(step) = self.steps().get(stop) {
            self.on_pick.send(*step);
        }
    }

    /// The numbers the pointer goes to: all of them, or of more than a chart has pixels some that
    /// stand as far apart as each other.
    fn steps(&self) -> Vec<usize> {
        let count = self.count();
        if count <= STEPS {
            return (0..count).collect();
        }
        (0..STEPS).map(|at| at * (count - 1) / (STEPS - 1)).collect()
    }

    fn count(&self) -> usize {
        self.lines.iter().map(|line| line.points.len()).max().unwrap_or_default()
    }

    /// The numbers from the least any line has, or 0, to the most.
    fn ends(&self) -> [f32; 2] {
        let [least, most] = ends(self.lines.iter().flat_map(|line| line.points.iter().copied()));
        if most > least { [least.min(0.0), most] } else { [0.0, most.max(1.0)] }
    }

    fn drawn(&self, ends: [f32; 2]) -> View {
        let mut picture = drawing(Drawing::new(1.0, 1.0)).spread_out();
        for down in [0.0, 0.5, 1.0] {
            let rule = Drawing::default().line(vec![[0.0, down], [1.0, down]], 1.0, Color::Line);
            picture = picture.draws(rule);
        }
        let drawn = self.lines.iter().enumerate().filter(|(_, line)| line.points.len() > 1);
        for (at, Line { points, color, .. }) in drawn {
            let color = *color;
            // Shades of more than one line would only be mud.
            if self.lines.len() == 1 {
                picture =
                    picture.area("under", |area| area.path(under(points, ends)).fill(shade(color)));
            }
            picture = picture
                .area(at, |area| area.path(line(points, ends)).edge(2.0, color).round_ends());
        }
        picture.width(share(1.0)).height(share(1.0))
    }

    /// The line under the pointer, a dot on each line, and the tip.
    fn at_the_pointer(&self, ends: [f32; 2], over: &Pointer, steps: &[usize]) -> Vec<View> {
        let across = over.x().over(0.0, 1.0);
        let rule = column(()).fill(Color::EDGE).width(1.0).height(share(1.0));
        let mut all = vec![rule.at(across.clone(), 0.0)];
        for Line { points, color, .. } in &self.lines {
            let down = |along: fn(f32) -> f32| {
                let steps = steps.iter().filter(|at| **at < points.len());
                let places = steps.map(|at| place(*at, points, ends));
                over.x().along(places.map(|[x, y]| (x, along(y))).collect::<Vec<_>>())
            };
            // It stands on its point with its middle.
            let dot = column(()).size(DOT).corners(Corners::Round).fill(*color);
            let dot = dot.edge(2.0, Color::Surface).at(across.clone(), down(|share| share));
            let half = DOT / 2.0;
            all.push(
                dot.shift(over.x().over(-half, half), down(|share| share.mul_add(DOT, -DOT / 2.0))),
            );
        }
        let mut tip = Vec::new();
        if !self.names.is_empty() {
            tip.push(
                small(over.names(steps.iter().filter_map(|at| self.names.get(*at)).cloned()))
                    .muted(),
            );
        }
        for Line { name, points, color } in &self.lines {
            let numbers = steps.iter().filter_map(|at| points.get(*at));
            let numbers = over.names(numbers.map(|value| number(*value)));
            tip.push(row((dot(*color), small(name.clone()), text(numbers).strong())).gap(6.0));
        }
        let tip =
            column(tip).gap(2.0).pad(Space::Small).fill(Color::Surface).edge(1.0, Color::EDGE);
        // It stands at the foot where a line is high, so it lies over none of its points.
        let highest = |at: usize| {
            self.lines.iter().map(|line| place(at, &line.points, ends)[1]).fold(1.0, f32::min)
        };
        let count = self.count();
        let foot = steps.iter().map(|at| (share_of(*at, count), f32::from(highest(*at) < 0.5)));
        let foot = over.x().along(foot.collect::<Vec<_>>());
        all.push(tip.corners(Corners::Control).floating().at(across, foot));
        all
    }
}

/// Where the step `at` of so many stands, in shares of the way.
fn share_of(at: usize, steps: usize) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "a chart has a few hundred points")]
    let share = at as f32 / steps.saturating_sub(1).max(1) as f32;
    share
}

fn dot(color: Color) -> View {
    column(()).size(8.0).corners(Corners::Round).fill(color).align(Align::Center)
}

/// Whole numbers whole, others with one digit behind the point.
fn number(value: f32) -> String {
    let places = usize::from(value.fract().abs() > 0.05);
    crate::words::decimal(value.into(), places)
}

impl Component for Chart {
    fn view(&self) -> View {
        let (ends, group) = (self.ends(), format!("chart {}", self.name));
        let (steps, count) = (self.steps(), self.count());
        let over = pointer(&group).stops(steps.iter().map(|at| share_of(*at, count)));
        let seen = |view: View| {
            view.hidden().when(within(&group, Hover | FocusWithin), Painted::shown).eases(90)
        };
        let follows = self.at_the_pointer(ends, &over, &steps).into_iter().map(seen);
        let plot = stack(std::iter::once(self.drawn(ends)).chain(follows).collect::<Vec<_>>());
        let plot = plot.group(&group).named(self.name.clone()).height(self.height).grow();
        let plot = if self.on_pick.is_heard() {
            // The line under the pointer says enough: it gets no ground of what is clicked.
            plot.on(Click, over.picks(Self::pick))
                .when(Hover, |look| look.fill(Color::Rgba(0, 0, 0, 0)))
        } else {
            plot
        };
        let words = |words: String| small(words).muted().one_line();
        let sides = column((words(number(ends[1])), spacer(), words(number(ends[0]))));
        let sides = sides.height(self.height).align(Align::End);
        let foot = match (self.names.first(), self.names.last()) {
            (Some(first), Some(last)) if self.names.len() > 1 => {
                row((words(first.clone()), spacer(), words(last.clone()))).into_views()
            }
            _ => Vec::new(),
        };
        let key = |line: &Line| row((dot(line.color), small(line.name.clone()))).gap(6.0);
        let keys = if self.lines.len() > 1 {
            vec![row(self.lines.iter().map(key).collect::<Vec<_>>()).gap(Space::Medium)]
        } else {
            Vec::new()
        };
        let plot = row((sides, column((plot, foot)).gap(4.0).grow())).align(Align::Start);
        column((keys, plot)).gap(Space::Small)
    }
}

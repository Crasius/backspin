use backspin_contract::drawing::{Color, Drawing};
use backspin_contract::view::{Align, Corners, Space, Tone};

use super::spark::{ends, line, place, shade, under};
use super::{Example, example};
use crate::action::Action;
use crate::view::live::picks;
use crate::view::{
    Alive, Children, Click, FocusWithin, Hover, IntoView, Painted, Pointer, Read, View, column,
    drawing, pointer, row, share, small, spacer, stack, text, within,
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
pub fn chart(name: impl Into<String>) -> Chart {
    Chart { name: name.into(), names: Vec::new(), lines: Vec::new(), high: 160.0, picks: None }
}

/// See [`chart`].
#[must_use = "it is a view once it stands in one"]
pub struct Chart {
    name: String,
    names: Vec<String>,
    lines: Vec<Line>,
    high: f32,
    picks: Option<Box<Picks>>,
}

/// Puts what a click does on the lines; it gets where the pointer goes to, and the number there.
type Picks = dyn FnOnce(View, Vec<(f32, usize)>) -> View;

struct Line {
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
    /// What the steps are called: the days, the rounds.
    pub fn names(mut self, own: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.names = own.into_iter().map(Into::into).collect();
        self
    }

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

    /// The height of the lines, in points.
    pub fn height(mut self, points: f32) -> Self {
        self.high = points;
        self
    }

    /// A click on a step, or Enter on the one the arrows went to: `Self::jump` gets its number.
    pub fn on_pick<T: 'static, M: 'static>(mut self, action: impl Action<T, usize, M>) -> Self {
        self.picks = Some(Box::new(move |view, stops| view.on(Click, picks(action, stops))));
        self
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
        self.lines.iter().map(|own| own.points.len()).max().unwrap_or_default()
    }

    /// The numbers from the least any line has, or 0, to the most.
    fn ends(&self) -> [f32; 2] {
        let [least, most] = ends(self.lines.iter().flat_map(|own| own.points.iter().copied()));
        if most > least { [least.min(0.0), most] } else { [0.0, most.max(1.0)] }
    }

    fn drawn(&self, ends: [f32; 2]) -> View {
        let mut own = drawing(Drawing::new(1.0, 1.0)).spread_out();
        for at in [0.0, 0.5, 1.0] {
            own = own.draws(Drawing::default().line(vec![[0.0, at], [1.0, at]], 1.0, Color::Line));
        }
        for (at, one) in self.lines.iter().enumerate().filter(|(_, own)| own.points.len() > 1) {
            let (points, color) = (&one.points, one.color);
            // Shades of more than one line would only be mud.
            if self.lines.len() == 1 {
                own = own.area("under", |own| own.path(under(points, ends)).fill(shade(color)));
            }
            own = own.area(at, |own| own.path(line(points, ends)).edge(2.0, color).round_ends());
        }
        own.width(share(1.0)).height(share(1.0))
    }

    /// The line under the pointer, a dot on each line, and the tip.
    fn at_the_pointer(&self, ends: [f32; 2], over: &Pointer, steps: &[usize]) -> Vec<View> {
        let across = over.x().over(0.0, 1.0);
        let rule = column(()).fill(Color::EDGE).width(1.0).height(share(1.0));
        let mut all = vec![rule.at(across.clone(), 0.0)];
        for one in &self.lines {
            let down = |own: fn(f32) -> f32| {
                let steps = steps.iter().filter(|at| **at < one.points.len());
                let places = steps.map(|at| place(*at, &one.points, ends));
                over.x().along(places.map(|[x, y]| (x, own(y))).collect::<Vec<_>>())
            };
            // It stands on its point with its middle.
            let dot = column(()).size(DOT).corners(Corners::Round).fill(one.color);
            let dot = dot.edge(2.0, Color::Surface).at(across.clone(), down(|own| own));
            let half = DOT / 2.0;
            all.push(
                dot.shift(over.x().over(-half, half), down(|own| own.mul_add(DOT, -DOT / 2.0))),
            );
        }
        let mut tip = Vec::new();
        if !self.names.is_empty() {
            tip.push(
                small(over.names(steps.iter().filter_map(|at| self.names.get(*at)).cloned()))
                    .muted(),
            );
        }
        for one in &self.lines {
            let numbers = steps.iter().filter_map(|at| one.points.get(*at));
            let numbers = over.names(numbers.map(|own| number(*own)));
            tip.push(
                row((dot(one.color), small(one.name.clone()), text(numbers).strong())).gap(6.0),
            );
        }
        let tip =
            column(tip).gap(2.0).pad(Space::Small).fill(Color::Surface).edge(1.0, Color::EDGE);
        // It stands at the foot where a line is high, so it lies over none of its points.
        let highest = |at: usize| {
            self.lines.iter().map(|own| place(at, &own.points, ends)[1]).fold(1.0, f32::min)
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
    let own = at as f32 / steps.saturating_sub(1).max(1) as f32;
    own
}

fn dot(color: Color) -> View {
    column(()).size(8.0).corners(Corners::Round).fill(color).align(Align::Center)
}

/// Whole numbers whole, others with one digit behind the point.
fn number(own: f32) -> String {
    let places = usize::from(own.fract().abs() > 0.05);
    crate::words::decimal(own.into(), places)
}

impl IntoView for Chart {
    #[track_caller]
    fn into_view(self) -> View {
        let (ends, group) = (self.ends(), format!("chart {}", self.name));
        let (steps, count) = (self.steps(), self.count());
        let over = pointer(&group).stops(steps.iter().map(|at| share_of(*at, count)));
        let seen = |own: View| {
            own.hidden().when(within(&group, Hover | FocusWithin), Painted::shown).eases(90)
        };
        let follows = self.at_the_pointer(ends, &over, &steps).into_iter().map(seen);
        let plot = stack(std::iter::once(self.drawn(ends)).chain(follows).collect::<Vec<_>>());
        let plot = plot.group(&group).named(self.name.clone()).height(self.high).grow();
        let plot = match self.picks {
            Some(own) => {
                let places = steps.iter().map(|at| (share_of(*at, count), *at));
                // The line under the pointer says enough: it gets no ground of what is clicked.
                own(plot, places.collect()).when(Hover, |own| own.fill(Color::Rgba(0, 0, 0, 0)))
            }
            None => plot,
        };
        let words = |own: String| small(own).muted().one_line();
        let sides = column((words(number(ends[1])), spacer(), words(number(ends[0]))));
        let sides = sides.height(self.high).align(Align::End);
        let foot = match (self.names.first(), self.names.last()) {
            (Some(first), Some(last)) if self.names.len() > 1 => {
                row((words(first.clone()), spacer(), words(last.clone()))).into_views()
            }
            _ => Vec::new(),
        };
        let key = |own: &Line| row((dot(own.color), small(own.name.clone()))).gap(6.0);
        let keys = if self.lines.len() > 1 {
            vec![row(self.lines.iter().map(key).collect::<Vec<_>>()).gap(Space::Medium)]
        } else {
            Vec::new()
        };
        let plot = row((sides, column((plot, foot)).gap(4.0).grow())).align(Align::Start);
        column((keys, plot)).gap(Space::Small)
    }
}

pub(super) fn examples() -> Vec<Example> {
    let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let kills = [14.0, 9.0, 21.0, 16.0, 11.0, 27.0, 19.0];
    let both = chart("Kills and deaths").names(days).line("Kills", kills);
    vec![
        example(
            "one line",
            chart("Clips a day").names(days).line("Clips", [3.0, 8.0, 5.0, 9.0, 12.0, 7.0, 14.0]),
        ),
        example(
            "two lines",
            both.line_in(Tone::Bad, "Deaths", [8.0, 11.0, 6.0, 12.0, 10.0, 9.0, 13.0]),
        ),
        example("one step", chart("Wins").line("Wins", [3.0])),
    ]
}

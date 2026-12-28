//! The preview under the options of a play of the game: the latest match's play as the choices
//! make it, before one is made.
//!
//! It costs two small pictures and no video: the title, drawn once at the preview's size, and the
//! picture the library keeps beside the clip, which stands for the clip. Both are made when the tab
//! first shows and go with the page. It asks for frames only while the user plays it.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use bsp_i18n::{decimal, t};
use bsp_model::clip::{AudioTrackKind, Sidecar};
use bsp_store::library::picture;
use egui::accesskit::Role;
use egui::{Color32, ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, WidgetInfo, vec2};
use ui_theme::theme::{self, icons, tokens};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::layout::panel::{ROW_PAD_X, card, group_title, message};

use crate::card::Card;
use crate::clips::{self, Clip};
use crate::jobs::Work;
use crate::montage::{Cut, Source};
use crate::play::{Options, Play};
use crate::told::Known;

/// The width the pictures are made in (our own: a column of the page at 1x).
const WIDTH: u32 = 560;
/// How many of a game's newest clips are asked for a play (our own).
const TRIES: usize = 12;
/// The widest the picture shows.
const SHOWN: f32 = 440.0;
const BAR: f32 = 6.0;

/// The play the preview shows.
#[derive(Debug, PartialEq)]
pub struct Sample {
    pub card: Card,
    pub play: Play,
    /// The clip it is from.
    pub source: Source,
}

/// Each game's play of its latest match that has one, the newest first.
pub fn samples(clips: &[Clip], known: &Known) -> Vec<Sample> {
    let mut newest: Vec<&Clip> = clips.iter().filter(|clip| !clip.is_edit()).collect();
    newest.sort_by_key(|clip| std::cmp::Reverse(clip.played));
    let mut found: Vec<Sample> = Vec::new();
    let mut asked: HashMap<&str, usize> = HashMap::new();
    for clip in newest {
        let game = clip.sidecar.game.as_str();
        let tries = asked.entry(game).or_default();
        if *tries == TRIES {
            continue;
        }
        *tries += 1;
        if let Ok(Work::Play { source, play, card, .. }) =
            clips::work(clips::PLAY, &clip.id, clips, known, &Cut::default())
        {
            found.push(Sample { card: *card, play, source: *source });
            // One is enough.
            *tries = TRIES;
        }
    }
    found
}

/// How long the parts of a play are, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Times {
    pub title: f32,
    /// Before the first kill, what the title fades over included.
    pub before: f32,
    pub kills: f32,
    pub after: f32,
    pub fade: f32,
    pub ending: f32,
}

impl Times {
    pub fn total(&self) -> f32 {
        self.title + self.before + self.kills + self.after
    }

    /// How much of the title and of the black at the end lies over the clip `at` seconds in.
    fn over(&self, at: f32) -> (f32, f32) {
        let share = |part: f32, whole: f32| {
            if whole > 0.0 { (part / whole).clamp(0.0, 1.0) } else { 1.0 }
        };
        let title = if at <= self.title { 1.0 } else { 1.0 - share(at - self.title, self.fade) };
        (title, 1.0 - share(self.total() - at, self.ending))
    }
}

/// The preview's own state.
#[derive(Default)]
pub struct Preview {
    /// The title as it was drawn last, and the picture of the clip it is before.
    title: Option<(Card, TextureHandle)>,
    still: Option<(PathBuf, Option<TextureHandle>)>,
    /// When the user started it, on the page's clock.
    since: Option<f64>,
}

impl Preview {
    pub fn show(&mut self, ui: &mut Ui, sample: Option<&Sample>, options: &Options) {
        group_title(ui, t!("preview.title"));
        card(ui, None, |ui, rows| {
            let Some(sample) = sample else {
                message(ui, t!("preview.none"), Tone::Neutral, None);
                return;
            };
            let times = sample.play.times(options, &sample.source.sidecar);
            let at = self.at(ui, times.total());
            let total = t!("preview.lasts", seconds = decimal(f64::from(times.total()), 1));
            rows.setting(ui, (&total, Some(t!("preview.hint"))), |ui| {
                let (icon, name) = match at {
                    Some(_) => (icons::STOP, t!("preview.stop")),
                    None => (icons::PLAY, t!("preview.play")),
                };
                if Button::secondary(name).with_icon(icon).show(ui).clicked() {
                    let now = ui.input(|input| input.time);
                    self.since = at.is_none().then_some(now);
                    ui.ctx().request_repaint();
                }
            });
            self.picture(ui, sample, options, times.over(at.unwrap_or(0.0)));
            bar(ui, &times, at);
            message(ui, &heard(&sample.source.sidecar, options), Tone::Neutral, None);
        });
    }

    /// How far the preview is; `None` while it rests. It asks for the next frame.
    fn at(&mut self, ui: &Ui, total: f32) -> Option<f32> {
        let at = ui_theme::narrow(ui.input(|input| input.time) - self.since?);
        if at >= total {
            self.since = None;
            return None;
        }
        ui.ctx().request_repaint();
        Some(at)
    }

    fn picture(
        &mut self,
        ui: &mut Ui,
        sample: &Sample,
        options: &Options,
        (title, black): (f32, f32),
    ) {
        let of = sample.source.sidecar.video;
        let height = (of.height * WIDTH / of.width.max(1)).clamp(1, WIDTH);
        let card = options.shown(&sample.card);
        if self.title.as_ref().is_none_or(|(drawn, _)| *drawn != card) {
            let drawn = card.pixels(WIDTH, height);
            self.title = drawn.map(|pixels| {
                let image =
                    ColorImage::from_rgba_premultiplied([WIDTH as usize, height as usize], &pixels);
                let texture = ui.ctx().load_texture("play title", image, TextureOptions::LINEAR);
                (card, texture)
            });
        }
        let video = &sample.source.video;
        if self.still.as_ref().is_none_or(|(of, _)| of != video) {
            self.still = Some((video.clone(), still(ui, video)));
        }
        let still = self.still.as_ref().and_then(|(_, still)| still.as_ref());
        // The settings above stay in view: a wide column has black beside the picture.
        let width = (ui.available_width() - 2.0 * ROW_PAD_X).min(SHOWN);
        #[expect(clippy::cast_precision_loss, reason = "a small picture's sides")]
        let size = vec2(width, width * height as f32 / WIDTH as f32);
        let (row, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, t!("preview.title")));
        let rect = Rect::from_center_size(row.center(), size);
        let radius = tokens::RADIUS_SMALL;
        ui.painter().rect_filled(row.shrink2(vec2(ROW_PAD_X, 0.0)), radius, Color32::BLACK);
        let paint = |texture: &TextureHandle, kept: f32| {
            let tint = Color32::WHITE.gamma_multiply(kept);
            egui::Image::new(texture).tint(tint).paint_at(ui, rect);
        };
        if let Some(still) = still.filter(|_| title < 1.0) {
            paint(still, 1.0);
        }
        if let Some((_, texture)) = self.title.as_ref().filter(|_| title > 0.0) {
            paint(texture, title);
        }
        ui.painter().rect_filled(rect, 0, Color32::BLACK.gamma_multiply(black));
    }
}

/// The picture the library keeps beside `video`.
fn still(ui: &Ui, video: &Path) -> Option<TextureHandle> {
    let jpeg = fs::read(picture::picture_path(video)).ok()?;
    let read = picture::decode(&jpeg, WIDTH).ok()?;
    let size = [read.width as usize, read.height as usize];
    let image = ColorImage::from_rgba_unmultiplied(size, &read.pixels);
    Some(ui.ctx().load_texture("play still", image, TextureOptions::LINEAR))
}

/// The parts of the play as a bar, its kills in the kills' colour, with the place `at`.
fn bar(ui: &mut Ui, times: &Times, at: Option<f32>) {
    let palette = theme::palette(ui.ctx());
    ui.add_space(tokens::SPACE_S);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR), Sense::hover());
    let row = row.shrink2(vec2(ROW_PAD_X, 0.0));
    let place = |at: f32| row.left() + row.width() * at / times.total().max(f32::EPSILON);
    let parts = [
        (times.title, palette.text_faint),
        (times.before, palette.control),
        // One kill alone has no length: it shows as a mark.
        (times.kills, palette.markers.kill),
        (times.after, palette.control),
    ];
    let mut from = 0.0;
    for (length, color) in parts {
        let to = from + length;
        let right = place(to).max(place(from) + 2.0);
        let part = Rect::from_x_y_ranges(place(from)..=right, row.y_range());
        ui.painter().rect_filled(part, 1, color);
        from = to;
    }
    if let Some(at) = at {
        let line = egui::Stroke::new(2.0, palette.text_primary);
        ui.painter().vline(place(at), row.expand(3.0).y_range(), line);
    }
}

/// The sounds a play of the clip `sidecar` keeps.
fn heard(sidecar: &Sidecar, options: &Options) -> String {
    let all = AudioTrackKind::ALL;
    let is_there = |kind: &AudioTrackKind| {
        sidecar.audio.is_empty() || sidecar.audio.iter().any(|track| track.kind == *kind)
    };
    let kept = all.into_iter().filter(|kind| options.keeps(*kind)).filter(is_there);
    let names: Vec<&str> = kept.map(AudioTrackKind::label).collect();
    if names.is_empty() {
        return t!("preview.silent").to_owned();
    }
    t!("preview.sound", tracks = names.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMES: Times =
        Times { title: 2.0, before: 3.0, kills: 1.0, after: 4.0, fade: 1.0, ending: 2.0 };

    #[test]
    fn the_title_gives_way_and_the_end_goes_black() {
        assert!((TIMES.total() - 10.0).abs() < 0.001);
        let near = |at: f32, (title, black): (f32, f32)| {
            let over = TIMES.over(at);
            let is_near = (over.0 - title).abs() < 0.001 && (over.1 - black).abs() < 0.001;
            assert!(is_near, "{at}: {over:?}");
        };
        near(0.0, (1.0, 0.0));
        near(2.0, (1.0, 0.0));
        near(2.5, (0.5, 0.0));
        near(3.0, (0.0, 0.0));
        near(9.0, (0.0, 0.5));
        near(10.0, (0.0, 1.0));
        let hard = Times { fade: 0.0, ending: 0.0, ..TIMES };
        assert_eq!(
            (hard.over(1.9), hard.over(2.1), hard.over(9.9)),
            ((1.0, 0.0), (0.0, 0.0), (0.0, 0.0))
        );
    }
}

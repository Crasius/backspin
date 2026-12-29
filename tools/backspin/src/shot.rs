//! `backspin shot`: the views a test looks at, as pictures.
//!
//! A test says `app.page("week").shot("a full week")`; it already has the clips and the state that
//! make the view worth a look. This runs the tests with a folder for what they show, and draws
//! each with the app's own widgets, off the screen. The add-on's pictures are its own; a clip's
//! picture is a painted one.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use backspin::test::Shot;
use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, FromHost, ToHost};
use backspin_contract::place::{Content, Contribution, Place};
use backspin_contract::view::{Picture, Shows};
use backspin_contract::{Blob, decode, encode};
use bsp_model::settings::Theme;
use egui::{Color32, ColorImage, Context, Rect, TextureHandle, TextureOptions, Ui, Vec2, vec2};
use egui_kittest::Harness;
use ui_theme::theme::{self, tokens};
use ui_view::{Added, Kept, Link, Painter, Parts, Pictures, Places, Shown};

use crate::project::Project;
use crate::{Result, build, say};

/// A page as it is in a window of common size, and what stands beside something else.
const PAGE: Vec2 = Vec2::new(1100.0, 720.0);
const PART: Vec2 = Vec2::new(380.0, 460.0);
/// A clip on the wall.
const CLIP: Vec2 = Vec2::new(208.0, 117.0);

/// Draws what the tests of `projects` show, dark or light.
pub(crate) fn shot(projects: &[Project], is_light: bool) -> Result {
    for own in projects {
        let Some(code) = &own.code else { continue };
        let folder = code.target.join("shots").join(&own.package.id);
        // Yesterday's are no answer to today's tests.
        if folder.exists() {
            fs::remove_dir_all(&folder)
                .map_err(|error| format!("{}: {error}", folder.display()))?;
        }
        build::test_with_shots(own, &folder)?;
        let views = fs::read_dir(&folder).into_iter().flatten().flatten().map(|file| file.path());
        let mut views: Vec<_> =
            views.filter(|file| file.extension().is_some_and(|ending| ending == "view")).collect();
        views.sort();
        if views.is_empty() {
            return Err(format!(
                "{}: no test shows anything yet: app.page(\"..\").shot(\"a name\")",
                own.package.id
            ));
        }
        for view in views {
            let bytes = fs::read(&view).map_err(|error| error.to_string())?;
            let shot = decode::<Shot>(&bytes).map_err(|error| error.to_string())?;
            let name = view.file_stem().unwrap_or_default().to_string_lossy();
            say(draw(own, shot, is_light, &folder, &name)?.display());
            // Only the picture is for people. One that stays is overwritten by the next run.
            let _stays = fs::remove_file(&view);
        }
    }
    Ok(())
}

fn draw(own: &Project, shot: Shot, is_light: bool, folder: &Path, name: &str) -> Result<PathBuf> {
    let size = if shot.place == Place::Page { PAGE } else { PART };
    let contribution = Contribution::new("view", shot.place, own.package.name.as_str());
    let added =
        Added { addon: own.package.id.clone(), addon_name: own.package.name.clone(), contribution };
    let stage = Stage {
        places: Places::new(Box::new(Answers::with(&shot.content)), Box::new(NothingKept)),
        added,
        art: Art { folder: own.folder.clone(), made: HashMap::new() },
        parts: Stand,
    };
    let (theme, base) = if is_light {
        (Theme::Light, egui::Theme::Light)
    } else {
        (Theme::Dark, egui::Theme::Dark)
    };
    let mut harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(2.0)
        .with_theme(base)
        .with_context_setup(move |ctx: &Context| {
            theme::install(ctx, theme, true);
            ui_widgets::install(ctx);
        })
        .build_ui_state(|ui, stage: &mut Stage| stage.frame(ui), stage);
    harness.run();
    // Kittest would draw a pointer of its own into it.
    harness.set_render_cursor(false);
    let image = harness.render().map_err(|error| format!("{name}: {error}"))?;
    let path = folder.join(format!("{name}.png"));
    image.save(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(path)
}

/// One view in a window of its own.
struct Stage {
    places: Places,
    added: Added,
    art: Art,
    parts: Stand,
}

impl Stage {
    fn frame(&mut self, ui: &mut Ui) {
        self.places.begin_frame();
        let mut painter =
            Painter { places: &self.places, pictures: &mut self.art, parts: &mut self.parts };
        if self.added.contribution.place == Place::Page {
            painter.page(ui, &self.added, &About::None);
        } else {
            let inner = ui.max_rect().shrink(16.0);
            ui_widgets::within(ui, inner, |ui| painter.view(ui, &self.added, &About::None));
        }
    }
}

/// A count of tiles as a factor of points.
fn points(count: usize) -> f32 {
    u16::try_from(count).unwrap_or(u16::MAX).into()
}

/// The host's side: whatever is asked for is the one view.
struct Answers {
    content: Blob,
    waiting: RefCell<VecDeque<FromHost>>,
}

impl Answers {
    fn with(content: &Content) -> Self {
        Self { content: Blob(encode(content)), waiting: RefCell::default() }
    }
}

impl Link for Answers {
    fn send(&self, message: ToHost) {
        if let ToHost::Show { view, .. } = message {
            let content = self.content.clone();
            self.waiting.borrow_mut().push_back(FromHost::Shown { view, revision: 1, content });
        }
    }

    fn receive(&self) -> Option<FromHost> {
        self.waiting.borrow_mut().pop_front()
    }
}

struct NothingKept;

impl Kept for NothingKept {
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn keep(&self, _: &str, _: &[u8]) {}
}

/// The add-on's own pictures from its folder; every other one is painted.
struct Art {
    folder: PathBuf,
    made: HashMap<Picture, Option<TextureHandle>>,
}

impl Pictures for Art {
    fn picture(&mut self, ctx: &Context, _: &str, picture: &Picture, _: Vec2) -> Shown {
        let folder = &self.folder;
        let made = self.made.entry(picture.clone()).or_insert_with(|| {
            let image = match picture {
                Picture::Asset(path) => read(&folder.join(path))?,
                other => painted(&format!("{other:?}")),
            };
            Some(ctx.load_texture("shot", image, TextureOptions::LINEAR))
        });
        made.as_ref().map_or(Shown::Missing, |own| Shown::Ready(own.id(), own.size_vec2()))
    }
}

fn read(file: &Path) -> Option<ColorImage> {
    let image = image::open(file).ok()?.to_rgba8();
    let size = [usize::try_from(image.width()).ok()?, usize::try_from(image.height()).ok()?];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

/// Two colours into each other, others for every name.
fn painted(name: &str) -> ColorImage {
    let seed = name.bytes().fold(7_u8, |sum, byte| sum.wrapping_mul(31) ^ byte);
    let mut image = ColorImage::filled([64, 36], Color32::BLACK);
    for (at, pixel) in image.pixels.iter_mut().enumerate() {
        let part = u8::try_from(at / 64 * 3).unwrap_or(0);
        *pixel = Color32::from_rgb(seed / 2 + part / 2, 90 - part / 2, 140 - seed / 3 + part / 3);
    }
    image
}

/// The app's own big parts, as plain surfaces.
struct Stand;

impl Parts for Stand {
    fn clips(&mut self, ui: &mut Ui, clips: &[ClipId], in_one_line: bool) {
        let gap = 12.0;
        let across = columns(ui.available_width(), gap);
        let from = ui.max_rect().min;
        for at in 0..if in_one_line { clips.len().min(across) } else { clips.len() } {
            let step = CLIP + Vec2::splat(gap);
            let place = [at % across, at / across].map(points);
            let rect = Rect::from_min_size(from + vec2(place[0], place[1]) * step, CLIP);
            let shade = 40 + u8::try_from(at % 5 * 9).unwrap_or(0);
            ui.painter().rect_filled(rect, tokens::RADIUS_TILE, Color32::from_rgb(shade, 60, 84));
        }
    }

    fn clips_height(
        &mut self,
        _: &Context,
        clips: &[ClipId],
        in_one_line: bool,
        width: f32,
    ) -> f32 {
        let lines = if in_one_line { 1 } else { clips.len().div_ceil(columns(width, 12.0)) };
        points(lines) * (CLIP.y + 12.0)
    }

    fn player(&mut self, ui: &mut Ui, _: ClipId) {
        ui.painter().rect_filled(ui.max_rect(), tokens::RADIUS_MEDIUM, Color32::BLACK);
    }

    fn show_on_wall(&mut self, _: &str, _: &Shows) {}

    fn on_wall(&self, _: &str) -> Option<String> {
        None
    }

    fn open_url(&mut self, _: &str) {}

    fn close(&mut self) {}
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few columns")]
fn columns(width: f32, gap: f32) -> usize {
    (((width + gap) / (CLIP.x + gap)) as usize).max(1)
}

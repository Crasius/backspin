//! The app as pictures for the documentation show it: a wall of clips of a game nobody plays
//! ([`scenery`]), add-ons beside it, and next to each picture a file that says where everything on it
//! is. `scripts/catalog.py` makes the map of the window and the pictures of the examples from them.
//!
//! Without `BSP_SHOTS` nothing is written, and the walks over the app are its tests.

use std::path::Path;
use std::sync::Arc;

use backspin_contract::area::AppArea;
use bsp_model::clip::{AudioTrackInfo, AudioTrackKind, Facet, FacetKind};
use bsp_model::control::RunningGame;
use bsp_model::game::{DetectedGame, Discovery, GameId};
use bsp_model::settings::Theme;
use bsp_model::stats::RecorderState;
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use egui::{Pos2, Rect, Shape, Vec2, ViewportId, vec2};
use egui_kittest::kittest::Queryable;
use gallery::place::GAME;
use ui_theme::test_support::shots;

use super::clips::{Clip, NOW_MS};
use super::{Stage, World, organised, scenery};
use crate::app::ui_state::UiState;

pub const GAME_NAME: &str = "Harborlight";
/// The pixels of a point in the pictures.
const SCALE: f32 = 2.0;

/// Each clip: its title, its map, the tags on it. The newest is first, and those with a video are
/// those the player shows.
const CLIPS: [(&str, &str, &[&str]); 12] = [
    ("Last stand at the mill", "Old Mill", &["mvp", "nova"]),
    ("Four in a row", "Old Mill", &[]),
    ("The long way round", "Old Mill", &["nova"]),
    ("Down to one", "Old Mill", &[]),
    ("Harbor at dawn", "Harbor", &["mvp"]),
    ("Through the smoke", "Harbor", &[]),
    ("No way out", "Harbor", &["nova"]),
    ("Two for one", "Harbor", &[]),
    ("Rooftop run", "Skyline", &[]),
    ("One second left", "Skyline", &["mvp"]),
    ("Behind the lines", "Skyline", &[]),
    ("Clean sweep", "Skyline", &["nova"]),
];
const PLAYABLE: usize = 3;

pub fn write_clips(world: &World) {
    let video = world.scratch.root.join("a long one.mp4");
    scenery::write_clip(&video);
    for (n, (title, map, tags)) in CLIPS.into_iter().enumerate() {
        let clip = Clip::new(u128::try_from(n + 1).unwrap());
        let clip =
            clip.of(GAME, GAME_NAME).titled(title).tagged(tags).moments("kill", &[4, 13, 17]);
        let clip = if n < PLAYABLE { clip.real() } else { clip };
        clip.seed(&world.scratch.paths(), Some(&video), |sidecar| {
            sidecar.duration = TimeSpan::from_secs(scenery::SECONDS);
            sidecar.audio = [AudioTrackKind::Game, AudioTrackKind::Microphone]
                .map(|kind| AudioTrackInfo { kind, sample_rate: 48_000, channels: 2 })
                .to_vec();
            sidecar.facets.extend(Facet::new(FacetKind::Map, map));
            sidecar.favourite = n == 0;
        });
    }
}

/// The app with these add-ons beside the one for collections, while the game runs, and the clock its
/// clips play by.
pub fn open(
    world: World,
    (left, size): (&UiState, Vec2),
    add_ons: impl FnOnce(bsp_addon_stage::Stage) -> bsp_addon_stage::Stage + 'static,
) -> (Stage, Arc<ManualClock>) {
    ui_player::test_support::draw(scenery::frame);
    let game = GameId::new(GAME);
    let run = RunningGame { game: game.clone(), pid: 40, buffering: true, parked: false };
    world.write_ui_state(left);
    world.recorder.set_status(RecorderState::Buffering { game: game.clone() }, Vec::new());
    world.recorder.set_running(vec![run]);
    world.recorder.set_detected(vec![DetectedGame {
        id: game,
        name: GAME_NAME.to_owned(),
        found: Discovery::Added,
        executables: vec!["harborlight.exe".to_owned()],
        first_seen: WallTime::from_unix_millis(NOW_MS),
        last_seen: WallTime::from_unix_millis(NOW_MS),
        record: true,
        judged: true,
        misses: 0,
    }]);
    world.recorder.serve();
    let mut parts = world.parts();
    parts.pictures = scenery::pictures();
    let now = WallTime::from_unix_millis(NOW_MS);
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), now));
    parts.clock = Arc::<ManualClock>::clone(&clock);
    let paths = world.scratch.paths();
    parts.host = organised::host_with(paths, now, organised::Beside::default(), add_ons);
    let mut stage = world.start_with(parts);
    let window = stage.harness.input_mut().viewports.entry(ViewportId::ROOT).or_default();
    window.native_pixels_per_point = Some(SCALE);
    stage.harness.set_size(size);
    scenery::on_stage(&stage.harness.ctx);
    stage.settle();
    (stage, clock)
}

/// Where the last frame painted `words` as one line, as far as it shows. `icon target` is an icon.
pub fn painted(stage: &Stage, words: &str) -> Vec<Rect> {
    let textures = stage.harness.ctx.tex_manager();
    let textures = textures.read();
    let is_icon = |shape: &egui::epaint::RectShape| {
        let brush = shape.brush.as_ref().and_then(|brush| textures.meta(brush.fill_texture_id));
        brush.is_some_and(|own| {
            own.name.strip_prefix(words).is_some_and(|rest| rest.starts_with(' '))
        })
    };
    let mut found = Vec::new();
    for clipped in &stage.harness.output().shapes {
        let mut waiting = vec![&clipped.shape];
        while let Some(shape) = waiting.pop() {
            let is_it = match shape {
                Shape::Vec(shapes) => {
                    waiting.extend(shapes);
                    false
                }
                Shape::Text(text) => text.galley.text().trim() == words,
                Shape::Rect(rect) => is_icon(rect),
                _ => false,
            };
            let rect = shape.visual_bounding_rect().intersect(clipped.clip_rect);
            if is_it && rect.is_positive() {
                found.push(rect);
            }
        }
    }
    found
}

/// Where nothing answers the pointer: the lower left corner.
pub fn corner(stage: &Stage) -> Pos2 {
    stage.harness.ctx.content_rect().left_bottom() + vec2(4.0, -4.0)
}

/// Puts the pointer there and runs until nothing goes on any more.
pub fn rest(stage: &mut Stage) {
    stage.move_to(corner(stage));
    stage.settle();
}

/// Where the clip called `title` stands on the wall.
pub fn card(stage: &Stage, title: &str) -> Rect {
    stage.harness.get_by_label_contains(&format!("{title},")).rect()
}

/// A picture of the app and what is where on it.
pub struct Screen<'a> {
    pub id: &'a str,
    pub title: &'a str,
    /// The example add-on it is about; nothing for the map of the window.
    pub of: Option<&'a str>,
    pub areas: Vec<(&'a AppArea, Rect)>,
    pub parts: Vec<Part<'a>>,
}

/// Something of an add-on on a picture.
pub struct Part<'a> {
    /// What puts it there: the method of `Setup`, or of an example its line of code.
    pub call: &'a str,
    pub title: &'a str,
    pub rect: Rect,
}

impl Screen<'_> {
    /// Writes the picture in both themes and what is where, where `BSP_SHOTS` names a folder.
    pub fn keep(&self, stage: &mut Stage) {
        let Some(folder) = std::env::var_os(shots::VAR) else { return };
        for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            ui_theme::theme::activate(&stage.harness.ctx, theme);
            stage.harness.run_steps(2);
            shots::save(&stage.harness, &format!("{}-{name}", self.id)).unwrap();
        }
        ui_theme::theme::activate(&stage.harness.ctx, Theme::Dark);
        stage.harness.step();
        let size = stage.harness.ctx.content_rect().size();
        let screen = serde_json::json!({
            "id": self.id, "title": self.title, "of": self.of, "scale": SCALE,
            "width": size.x, "height": size.y,
            "areas": self.areas.iter().map(|(area, rect)| area_line(area, *rect)).collect::<Vec<_>>(),
            "places": self.parts.iter().map(part_line).collect::<Vec<_>>(),
        });
        let file = Path::new(&folder).join(format!("{}.json", self.id));
        std::fs::write(file, serde_json::to_vec_pretty(&screen).unwrap()).unwrap();
    }
}

fn area_line(area: &AppArea, rect: Rect) -> serde_json::Value {
    let beside = area.beside.map(|side| format!("{side:?}"));
    let gives = format!("{:?}", area.gives);
    serde_json::json!({
        "name": area.name, "said": area.said, "rect": sides(rect), "beside": beside,
        "is_replaced": area.is_replaced, "gives": gives,
    })
}

fn part_line(part: &Part<'_>) -> serde_json::Value {
    serde_json::json!({ "call": part.call, "title": part.title, "rect": sides(part.rect) })
}

/// Its left and top end, its width and height.
fn sides(rect: Rect) -> [f32; 4] {
    [rect.left(), rect.top(), rect.width(), rect.height()]
}

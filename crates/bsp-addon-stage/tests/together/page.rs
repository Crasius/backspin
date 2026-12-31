//! The page of an add-on in a window, with others at work beside it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use backspin::contract::clip::{ClipId, Time};
use backspin::contract::link::About;
use backspin::contract::place::Place;
use backspin::contract::view::{Picture, Shows};
use bsp_addon_stage::Stage;
use bsp_model::settings::Theme;
use bsp_store::AppPaths;
use egui::{Context, Rect, Response, Ui, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use ui_view::{Own, Painter, Parts, Pictures, Places, Shown};

/// The test's result: 12 Nov 2026, 21:30 UTC.
const AT: Time = Time(1_794_519_000_000);

/// A folder of one test, gone with it.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("backspin-together-{}-{count}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    /// Its own name, which no other test has.
    pub fn name(&self) -> String {
        self.0.file_name().unwrap_or_default().display().to_string()
    }

    pub fn paths(&self) -> AppPaths {
        let at = |name: &str| self.0.join(name);
        AppPaths::new(at("config"), at("local"), at("clips"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}

/// These pages show no pictures and no parts of the app.
struct Nothing;

impl Pictures for Nothing {
    fn picture(&mut self, _: &Context, _: &str, _: &Picture, _: Vec2) -> Shown {
        Shown::Missing
    }
}

impl Parts for Nothing {
    fn title_of(&self, _: ClipId) -> Option<String> {
        None
    }

    fn touched(&mut self, _: ClipId, _: &Response, _: Own) {}

    fn show_on_wall(&mut self, _: &str, _: &Shows) {}

    fn on_wall(&self, _: &str) -> Option<String> {
        None
    }

    fn close(&mut self) {}
}

struct Window {
    stage: Stage,
    places: Places,
    _scratch: Scratch,
}

/// The first page an add-on brings, in a window.
pub struct Page(Harness<'static, Window>);

impl Page {
    /// With the add-ons `with` puts on the stage, all switched on.
    pub fn open(with: impl FnOnce(Stage) -> Stage) -> Self {
        let scratch = Scratch::new();
        let stage = with(Stage::new(scratch.paths(), AT));
        let own = Window { places: stage.places(), stage, _scratch: scratch };
        let page = Harness::builder()
            .with_size(vec2(900.0, 600.0))
            .with_theme(egui::Theme::Dark)
            .with_max_steps(64)
            .with_context_setup(|ctx: &Context| {
                ui_theme::test_support::install_with(ctx, Theme::Dark);
                ui_widgets::install(ctx);
            })
            .build_ui_state(|ui, own: &mut Window| own.frame(ui), own);
        let mut page = Self(page);
        page.0.run();
        page
    }

    /// The user switches an add-on on or off.
    pub fn switch(&mut self, id: &str, is_on: bool) {
        self.0.state().places.switch(id, is_on);
        self.0.run();
    }

    pub fn click(&mut self, words: &str) {
        self.0.get_by_label(words).click();
        self.0.run();
    }

    pub fn types(&mut self, field: &str, words: &str) {
        self.click(field);
        self.0.event(egui::Event::Text(words.to_owned()));
        self.0.run();
    }

    pub fn typed(&self, field: &str) -> String {
        self.0.get_by_label(field).value().unwrap_or_default()
    }

    pub fn says(&self, words: &str) -> bool {
        self.0.query_by_label(words).is_some()
    }

    /// Where these words stand, which are there once.
    pub fn at(&self, words: &str) -> Rect {
        self.0.get_by_label(words).rect()
    }
}

impl Window {
    fn frame(&self, ui: &mut Ui) {
        self.places.begin_frame();
        if let Some(own) = self.places.at(&Place::Page, None).first() {
            let (pictures, parts) = (&mut Nothing, &mut Nothing);
            Painter::new(&self.places, pictures, parts).page(ui, own, &About::None);
        }
        if self.stage.is_waiting() {
            ui.ctx().request_repaint();
        }
    }
}

//! The settings page of a storage add-on in a window: the add-on itself, drawn as the app draws it,
//! at the size the app gives a settings page (a 1440 by 900 window less the 228 px sidebar and the
//! 32 px head). What the user had before it is a settings file of the program before it, taken over
//! as at a first start.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use backspin::Addon;
use backspin_contract::clip::{ClipId, Time};
use backspin_contract::link::{About, ToHost};
use backspin_contract::op::{Op, Target};
use backspin_contract::place::Place;
use backspin_contract::storage::{Doing, Storage, StorageOp, StorageState};
use backspin_contract::view::{Picture, Shows};
use bsp_addon_stage::{Outside, Stage};
use bsp_cloud::KeyStore;
use bsp_i18n::language;
use bsp_model::addon::AddonId;
use bsp_model::settings::Theme;
use bsp_store::AppPaths;
use egui::accesskit::Role;
use egui::{Context, Ui, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use ui_theme::theme;
use ui_view::places::Wanted;
use ui_view::{Added, Painter, Parts, Pictures, Places, Shown};

/// The app's size of a settings page.
pub const PAGE: Vec2 = vec2(1212.0, 868.0);
/// The test's result: 12 Nov 2026, 21:30 UTC.
pub const AT: Time = Time(1_794_519_000_000);

/// A folder of one test, gone with it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("backspin-storages-{}-{count}", std::process::id());
        Self(std::env::temp_dir().join(name))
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
    fn clips(&mut self, _: &mut Ui, _: &[ClipId], _: bool) {}

    fn clips_height(&mut self, _: &Context, _: &[ClipId], _: bool, _: f32) -> f32 {
        0.0
    }

    fn player(&mut self, _: &mut Ui, _: ClipId) {}

    fn show_on_wall(&mut self, _: &str, _: &Shows) {}

    fn on_wall(&self, _: &str) -> Option<String> {
        None
    }

    fn close(&mut self) {}
}

/// What a page starts with.
#[derive(Clone)]
pub struct Had {
    /// The settings file of the program before the add-on, and its folder's name.
    pub before: Option<(&'static str, String)>,
    /// Puts the secrets of that program where it kept them.
    pub old_secrets: Option<fn(&KeyStore)>,
    /// The add-on's own.
    pub secrets: Vec<(&'static str, &'static str)>,
    /// The world outside.
    pub outside: Option<Rc<Outside>>,
    pub state: StorageState,
}

/// Nothing before it, and the app has just begun to look at the library.
impl Default for Had {
    fn default() -> Self {
        Self {
            before: None,
            old_secrets: None,
            secrets: Vec::new(),
            outside: None,
            state: StorageState { doing: Doing::Looking, ..StorageState::default() },
        }
    }
}

pub struct Bench {
    pub stage: Stage,
    places: Places,
    id: &'static str,
    _scratch: Scratch,
}

pub type Page = Harness<'static, Bench>;

impl Bench {
    /// The page of the add-on `T`, which is `id`, in a window of `size`.
    pub fn open<T: Addon>(id: &'static str, had: &Had, theme: Theme, size: Vec2) -> Page {
        let scratch = Scratch::new();
        let at = |name: &str| scratch.0.join(name);
        let paths = AppPaths::new(at("config"), at("local"), at("clips"));
        if let Some((name, settings)) = &had.before {
            let folder = paths.addon_dir(&AddonId::new(name).unwrap());
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("settings.json"), settings).unwrap();
        }
        let stage = Stage::new(paths, AT);
        if let Some(put) = had.old_secrets {
            put(&stage.keys().before());
        }
        if let Some(outside) = had.outside.clone() {
            stage.outside(move |op| outside(op));
        }
        let stage = stage.with::<T>(id, id, "cloud");
        for (name, value) in &had.secrets {
            stage.set_secret(id, name, value);
        }
        stage.set_storage(id, had.state.clone());
        ui_view::Link::send(&stage, ToHost::Language(language().tag.to_owned()));
        let bench = Self { places: stage.places(), stage, id, _scratch: scratch };
        let egui_theme = if theme == Theme::Light { egui::Theme::Light } else { egui::Theme::Dark };
        let mut page = Harness::builder()
            .with_size(size)
            .with_theme(egui_theme)
            .with_max_steps(64)
            .with_context_setup(move |ctx: &Context| {
                ui_theme::test_support::install_with(ctx, theme);
                ui_widgets::install(ctx);
            })
            .build_ui_state(|ui, bench: &mut Self| bench.frame(ui), bench);
        page.run();
        assert_eq!(page.state().asked(), [StorageOp::Show], "the page opened");
        page
    }

    fn frame(&self, ui: &mut Ui) {
        ui.painter().rect_filled(ui.max_rect(), 0, theme::palette(ui.ctx()).frame);
        self.places.begin_frame();
        let settings = self.places.at(&Place::Settings, None);
        let own = settings.iter().find(|own| own.addon == self.id);
        let own: Option<&Added> = own.map(std::convert::AsRef::as_ref);
        if let Some(own) = own {
            let (pictures, parts) = (&mut Nothing, &mut Nothing);
            Painter { places: &self.places, pictures, parts }.page(ui, own, &About::None);
        }
        if self.stage.is_waiting() {
            ui.ctx().request_repaint();
        }
    }

    /// The storage goes like this from now on.
    pub fn goes(&self, state: StorageState) {
        self.stage.set_storage(self.id, state);
    }

    /// Where clips go and by which rules, as the engine hears it.
    pub fn storage(&self) -> Storage {
        self.stage.storage(self.id).expect("a place is set up")
    }

    pub fn is_set_up(&self) -> bool {
        self.stage.storage(self.id).is_some()
    }

    /// What was opened outside the app since the last call.
    pub fn opened(&self) -> Vec<Target> {
        let asked = self.places.take_asked().into_iter();
        let opened = asked.filter_map(|own| {
            self.places.answer(own.ask, Ok(Vec::new()));
            let Wanted::Op(Op::Open(target)) = own.what else { return None };
            Some(target)
        });
        opened.collect()
    }

    /// What the user asked the storage for since the last call.
    pub fn asked(&self) -> Vec<StorageOp> {
        let mut asked = self.stage.asked_storages();
        // The add-on does that by itself after it read an account without a plan.
        asked.retain(|op| *op != StorageOp::Recheck);
        asked
    }
}

/// Changes how the storage goes, and draws the page.
pub fn goes(page: &mut Page, state: StorageState) {
    page.state().goes(state);
    page.run();
}

/// Scrolls the control named `label` (of `role`, when given) into the page and clicks it.
pub fn click(page: &mut Page, label: &str, role: Option<Role>) {
    let node = match role {
        Some(role) => page.get_by_role_and_label(role, label),
        None => page.get_by_label(label),
    };
    node.scroll_to_me();
    page.run();
    let node = match role {
        Some(role) => page.get_by_role_and_label(role, label),
        None => page.get_by_label(label),
    };
    node.click();
    page.run();
}

/// Types `text` into the field of `role` named `label`.
pub fn type_into(page: &mut Page, role: Role, label: &str, text: &str) {
    page.get_by_role_and_label(role, label).click();
    page.run();
    page.get_by_role_and_label(role, label).type_text(text);
    page.run();
}

/// Empties the field named `label`.
pub fn clear(page: &mut Page, label: &str) {
    page.get_by_role_and_label(Role::TextInput, label).click();
    page.run();
    page.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    page.key_press(egui::Key::Backspace);
    page.run();
}

pub fn is_disabled(page: &Page, label: &str) -> bool {
    page.get_by_label(label).accesskit_node().is_disabled()
}

/// Some painted words of the page hold `part` (the row's hint is painted, not a node).
pub fn painted(page: &Page, part: &str) -> bool {
    page.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, egui::epaint::Shape::Text(text) if text.galley.text().contains(part))
    })
}

pub fn shot(page: &mut Page, name: &str) {
    ui_theme::test_support::shots::save(page, name).unwrap();
}

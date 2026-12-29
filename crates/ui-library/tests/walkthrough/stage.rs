//! The add-on for collections and tags at work on the page (`bsp_addon_stage`), and what the app
//! around the page does for it (`bsp-app`'s `host::asks`): its small dialogs stand under what was
//! picked, its question in the app's dialog, its words in a toast, and a clip it changed is read
//! again.

use backspin_contract::clip::{ClipId as Id, Time};
use backspin_contract::link::ToHost;
use backspin_contract::op::{Fault, FaultKind, Op, Target};
use backspin_contract::place::{Contribution, Place};
use backspin_contract::view::{Shows, Tone};
use backspin_contract::{Blob, decode, encode};
use bsp_addon_stage::Stage;
use bsp_model::ids::ClipId;
use bsp_store::AppPaths;
use egui::{Context, Rect, Vec2};
use ui_base::runtime::Background;
use ui_library::Library;
use ui_theme::toasts::Toasts;
use ui_view::places::Wanted;
use ui_view::{Added, NoPictures, Painter, Parts, Picked, Places, popup};
use ui_widgets::layout::dialog::{self, Answer, Focus, Question};

use crate::support::NOW_MS;

const ADDON: &str = "organise";

/// The add-on, its places and what of it stands over the page.
pub struct Staged {
    stage: Stage,
    pub places: Places,
    pub pictures: NoPictures,
    sheets: Vec<Sheet>,
    questions: Vec<(u64, Op)>,
    has_stood: bool,
    /// The language the add-on was told last.
    language: &'static str,
}

struct Sheet {
    ask: u64,
    at: Picked,
    title: String,
    added: Added,
}

/// What a small dialog asked of the app.
#[derive(Default)]
struct Asked {
    shows: Option<Shows>,
    is_closed: bool,
}

impl Parts for Asked {
    fn clips(&mut self, _: &mut egui::Ui, _: &[Id], _: bool) {}

    fn clips_height(&mut self, _: &Context, _: &[Id], _: bool, _: f32) -> f32 {
        0.0
    }

    fn player(&mut self, _: &mut egui::Ui, _: Id) {}

    fn show_on_wall(&mut self, _: &str, shows: &Shows) {
        self.shows = Some(shows.clone());
    }

    fn on_wall(&self, _: &str) -> Option<String> {
        None
    }

    fn close(&mut self) {
        self.is_closed = true;
    }
}

impl Staged {
    pub fn new(paths: AppPaths) -> Self {
        let stage = Stage::new(paths, Time(NOW_MS));
        let stage = stage.with::<organise::TheAddon>(ADDON, "Collections and tags", "stack");
        let places = stage.places();
        let (sheets, questions) = (Vec::new(), Vec::new());
        let (pictures, language) = (NoPictures, "en");
        Self { stage, places, pictures, sheets, questions, has_stood: false, language }
    }

    /// Whether an answer waits for the next frame.
    pub fn is_waiting(&self) -> bool {
        self.stage.is_waiting()
    }

    /// Whether something of it stands over the page.
    pub fn is_open(&self) -> bool {
        !self.sheets.is_empty() || !self.questions.is_empty()
    }

    /// What it saved as `name`.
    pub fn saved<T: serde::de::DeserializeOwned>(&self, name: &str) -> Option<T> {
        self.stage.saved(ADDON, name).map(|Blob(value)| decode(&value).unwrap())
    }

    /// The start of a frame: does what the add-on asked for.
    pub fn follow(
        &mut self,
        ctx: &Context,
        library: &mut Library,
        (background, toasts): (&Background, &mut Toasts),
    ) {
        let language = bsp_i18n::language().tag;
        if std::mem::replace(&mut self.language, language) != language {
            self.places.send(ToHost::Language(language.to_owned()));
        }
        self.places.begin_frame();
        if let Some(clips) = self.places.take_changed_clips() {
            let clips: Vec<ClipId> =
                clips.into_iter().map(|clip| ClipId::from_u128(clip.0)).collect();
            library.read_again(&clips, background);
        }
        let now = ctx.input(|input| input.time);
        for (_, words) in self.places.take_failed() {
            toasts.warning(now, words, None);
        }
        for asked in self.places.take_asked() {
            let Wanted::Op(op) = asked.what else { panic!("{:?}", asked.what) };
            self.take(ctx, (library, toasts), asked.ask, op);
        }
    }

    fn take(
        &mut self,
        ctx: &Context,
        (library, toasts): (&mut Library, &mut Toasts),
        ask: u64,
        op: Op,
    ) {
        match op {
            Op::Open(Target::Wall(shows)) => library.show_of(ADDON, &shows),
            Op::Open(Target::Details(clip)) => {
                assert!(library.open_details(ClipId::from_u128(clip.0)));
            }
            Op::Sheet { id, title, is_popup: true, .. } => {
                let middle = Rect::from_center_size(ctx.content_rect().center(), Vec2::ZERO);
                let at = self.places.picked().unwrap_or(Picked { rect: middle, from: None });
                let contribution = Contribution::new(id, Place::Sheet, title.clone());
                let (addon, addon_name) = (ADDON.to_owned(), String::new());
                let added = Added { addon, addon_name, contribution };
                return self.sheets.push(Sheet { ask, at, title, added });
            }
            Op::CloseSheet { id } => {
                let at = self.sheets.iter().position(|sheet| sheet.added.contribution.id == id);
                if let Some(at) = at {
                    self.close(ctx, at);
                }
            }
            op @ Op::Confirm { .. } => return self.questions.push((ask, op)),
            Op::Tell { text, tone: Tone::Warning, .. } => {
                toasts.warning(ctx.input(|input| input.time), text, None);
            }
            op => panic!("the page's app does not do {op:?}"),
        }
        self.places.answer(ask, Ok(Vec::new()));
    }

    fn close(&mut self, ctx: &Context, at: usize) {
        let sheet = self.sheets.remove(at);
        self.places.answer(sheet.ask, Ok(Vec::new()));
        if let Some(from) = sheet.at.from {
            ctx.memory_mut(|memory| memory.request_focus(from));
        }
        ctx.request_repaint();
    }

    /// Draws what stands over the page.
    pub fn show(&mut self, ctx: &Context, library: &mut Library) {
        if let Some(sheet) = self.sheets.last() {
            let mut parts = Asked::default();
            let mut painter =
                Painter { places: &self.places, pictures: &mut self.pictures, parts: &mut parts };
            let id = egui::Id::unique(("stage popup", sheet.ask));
            let own = (id, sheet.title.as_str(), &sheet.added);
            let is_left = popup::show(ctx, &mut painter, own, &sheet.at);
            if is_left || parts.is_closed {
                self.close(ctx, self.sheets.len() - 1);
            }
            if let Some(shows) = parts.shows {
                library.show_of(ADDON, &shows);
            }
        }
        let Some((ask, Op::Confirm { title, text, yes, is_danger })) = self.questions.first()
        else {
            self.has_stood = false;
            return;
        };
        let ask = *ask;
        let lines: Vec<&str> = text.lines().collect();
        let question = Question {
            id: egui::Id::unique(("stage question", ask)),
            title,
            lines: &lines,
            yes,
            is_destructive: *is_danger,
            focus: Focus::No,
            is_new: !std::mem::replace(&mut self.has_stood, true),
        };
        let answer = match dialog::ask(ctx, &question) {
            Answer::Open => return,
            Answer::Yes => Ok(encode(&true)),
            Answer::No => Err(Fault { kind: FaultKind::Declined, text: "No".to_owned() }),
        };
        self.places.answer(ask, answer);
        self.questions.remove(0);
        self.has_stood = false;
        ctx.request_repaint();
    }
}

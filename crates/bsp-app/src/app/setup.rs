//! The first start: a welcome, then the few settings worth a look before the first game.
//!
//! - **The welcome** asks for the language and fills the window: the mark draws itself, one line says what Backspin does with
//!   the key that does it, which a click changes, a strip shows it (the last stretch of a session, and the clip the key
//!   takes out of it, back from now), and beside the words stands the recorder's codec test, live, so a driver
//!   that fails a codec shows before the first game instead of as a lost clip.
//! - **Your PC**: what suits it is set already (`ui_settings::recommended`), and the presets are one
//!   press. **Hotkeys, sound and clips**, and **the games** with auto clips. The rows are the settings'
//!   own, each with an info mark, so nobody has to open Settings before the first game.
//! - **What add-ons ask** ([`Place::FirstStart`]): a page for each add-on that is on and asks a new
//!   user something, under the same head and foot.
//! - **What you can do** ([`tips`]): the app's features in pictures.
//! - **When.** On the first start, which has no UI state file yet (`super::parts`), and from
//!   Settings, General, "Setup". There the values of a user who has chosen stay, and a button takes
//!   the recommended ones. Done and Skip both end it for good; a window closed in the middle begins
//!   again.
//! - **Motion.** The welcome plays once: the mark, then the words and the test rise into place.
//!   The clip then sweeps back over the strip. Under reduced motion everything stands from the
//!   first frame, and a window too short for the strip leaves it out. Each page slides in from the
//!   side it lies on.

mod tips;

use backspin_contract::link::About;
use backspin_contract::place::Place;
use bsp_i18n::{Text, t, text};
use bsp_model::clip::VideoCodec;
use bsp_model::control::codec_test::CodecVerdict;
use bsp_model::settings::{HotkeyAction, RecordingSettings};
use bsp_store::json_file::JsonLoad;
use egui::accesskit::Role;
use egui::{
    Align, Align2, Color32, Context, FontId, Layout, Rect, Response, Sense, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use ui_settings::{
    CodecTest, Level, SettingsPage, Setup, SetupPage, codec_test, quick, recommended,
};
use ui_theme::text::wrapped;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons, motion};
use ui_view::Painter;
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::controls::info;
use ui_widgets::layout::panel;

use super::host::parts::{self, AppParts};
use super::nav::{Move, Page};
use super::ui_state::{self, UiState};
use super::{App, actions};

/// The codecs the welcome tests, with what each is good for, in short and in full.
const CODECS: [(VideoCodec, Text, Text); 3] = [
    (VideoCodec::Av1, text!("welcome.av1"), text!("welcome.av1_how")),
    (VideoCodec::Hevc, text!("welcome.hevc"), text!("welcome.hevc_how")),
    (VideoCodec::H264, text!("welcome.h264"), text!("welcome.h264_how")),
];

/// The welcome's two columns: the words', the test's, the gap, and the least room around them.
const WORDS_WIDTH: f32 = 380.0;
const TEST_WIDTH: f32 = 340.0;
const COLUMN_GAP: f32 = 56.0;
const WELCOME_PAD: f32 = 24.0;
/// The welcome's mark, and its title's size: the one large line of the app. Ours.
const MARK: f32 = 104.0;
const TITLE: f32 = 34.0;
/// The strip: the room it takes with its labels, its bars, and the share of it the clip takes.
const STRIP: f32 = 88.0;
const BARS_HEIGHT: f32 = 52.0;
const BAR: f32 = 3.0;
const BAR_STEP: f32 = 6.0;
/// The columns' least room over the strip; words that take more lines push it down.
const COLUMNS_HEIGHT: f32 = 340.0;
/// The name the words' height is kept under.
const WORDS: &str = "welcome words";
const CLIP_SHARE: f32 = 0.62;
/// The least height of the welcome's room that holds the strip too.
const STRIP_FROM: f32 = 520.0;
/// The mark's drawing, and the rise of what follows it: when each part starts and how long and how
/// far it moves. Ours: under two seconds in all.
const DRAW: f64 = 0.9;
const RISE: f64 = 0.5;
const RISE_BY: f32 = 12.0;
const WORDS_AT: f64 = 0.35;
const TEST_AT: f64 = 0.5;
const STRIP_AT: f64 = 0.65;
const CLIP_AT: f64 = 1.1;
const CLIP_TAKES: f64 = 0.7;

/// A setup page's widest, and its title's size.
const PAGE_WIDTH: f32 = 960.0;
const PAGE_TITLE: f32 = 28.0;
/// A page's way in: how far from the side, how long, and how much later the page follows its title.
const SLIDE_BY: f32 = 28.0;
const BODY_AT: f64 = 0.06;
/// The foot's room around its buttons, and its progress line.
const PAD: f32 = tokens::SPACE_L;
const LINE: f32 = 3.0;

/// Where the first start stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// The welcome, and when it came up (`None` before its first frame).
    Welcome(Option<f64>),
    Page(SetupPage),
    /// The page of the add-on at this place among those that ask something.
    Added(usize),
    /// What the user can do.
    Tips,
}

/// The steps there are now, in their order.
fn steps(app: &App) -> Vec<Step> {
    let own = [
        Step::Welcome(None),
        Step::Page(SetupPage::Recording),
        Step::Page(SetupPage::Extras),
        Step::Page(SetupPage::Games),
    ];
    let added = app.host.places.at(&Place::FirstStart, None).len();
    own.into_iter().chain((0..added).map(Step::Added)).chain([Step::Tips]).collect()
}

/// Where `step` stands in `steps`; the last one for the page of an add-on that is off by now.
fn place_in(steps: &[Step], step: Step) -> usize {
    let is_it = |own: &Step| match (own, step) {
        (Step::Welcome(_), Step::Welcome(_)) => true,
        (own, step) => *own == step,
    };
    steps.iter().position(is_it).unwrap_or(steps.len() - 1)
}

/// What the user pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Skip,
    Back,
    Next,
}

/// The settings page on `setup`, its activity log naming a UI state file that could not be read;
/// on a first start it sets itself up for the PC (module doc).
pub fn settings_page(setup: Setup, ui_state: &JsonLoad<UiState>) -> SettingsPage {
    let mut page = SettingsPage::new(setup);
    // A window closed in the middle begins again, but what was taken or chosen by then stays.
    let is_untouched = page.settings().recording == RecordingSettings::default();
    if !ui_state.value.setup_seen && is_untouched {
        recommended::first_start(&mut page);
    }
    if let Some(note) = &ui_state.note {
        page.log(Level::Warning, ui_state::state_note(note));
    }
    page
}

/// Lets go of the pictures of the last page; they are read again when it shows.
pub fn forget_pictures(ctx: &Context) {
    tips::forget(ctx);
}

/// Shows the setup again: it changes nothing on its own.
pub fn again(app: &mut App) {
    app.settings.left(&app.host.places);
    app.setup = Some(Step::Welcome(None));
}

/// Carries out what was asked at the step at `place` of `steps`.
fn run(app: &mut App, ctx: &Context, (steps, place): (&[Step], usize), asked: Asked) {
    let next = match asked {
        Asked::Skip => None,
        Asked::Back => place.checked_sub(1),
        Asked::Next => Some(place + 1),
    };
    app.setup = next.and_then(|place| steps.get(place).copied());
    if app.setup.is_none() {
        tips::forget(ctx);
        // Opened again from General it ends there, where a change that waits for Apply has its bar.
        if !std::mem::replace(&mut app.ui_state.setup_seen, true) {
            recommended::setup_ended(&mut app.settings);
            // The setup has no Apply: its last button is it.
            if quick::is_held(&app.settings) {
                quick::apply_held(&mut app.settings, ctx.input(|input| input.time));
            }
            actions::navigate(app, ctx, Move::Open(Page::Library));
        }
    }
    ctx.request_repaint();
}

/// Draws the step over `body`, the whole window, and carries out what the user pressed; what the
/// settings ask of the shell.
pub fn show(app: &mut App, ui: &mut Ui, body: Rect) -> Option<ui_settings::Action> {
    let steps = steps(app);
    let place = place_in(&steps, app.setup?);
    let (asked, action) = if let Some(Step::Welcome(since)) = &mut app.setup {
        (show_welcome(ui, body, &mut app.settings, since), None)
    } else {
        let step = *steps.get(place)?;
        app.setup = Some(step);
        show_page(ui, body, (step, place, steps.len()), app)
    };
    if let Some(asked) = asked {
        run(app, &ui.ctx().clone(), (&steps, place), asked);
    }
    action
}

/// How far a part of the welcome that starts at `from` and takes `length` is (0 to 1).
fn part(ui: &Ui, since: f64, from: f64, length: f64) -> f32 {
    let now = ui.input(|input| input.time);
    if !motion::is_on(ui.ctx()) || now >= since + from + length {
        return 1.0;
    }
    ui.ctx().request_repaint();
    motion::ease_out(ui_theme::narrow(((now - since - from) / length).max(0.0)))
}

/// Draws the welcome over `body`; `since` keeps when it came up.
fn show_welcome(
    ui: &mut Ui,
    body: Rect,
    settings: &mut SettingsPage,
    since: &mut Option<f64>,
) -> Option<Asked> {
    let since = *since.get_or_insert_with(|| ui.input(|input| input.time));
    let mut room = body.shrink(WELCOME_PAD);
    let words: Option<f32> = ui.data(|data| data.get_temp(ui.scope_id().with(WORDS)));
    let columns = words.unwrap_or(0.0).max(COLUMNS_HEIGHT);
    let gap = tokens::SPACE_3XL;
    // The words' block and the strip under it stand in the middle together.
    let block = columns + gap + STRIP;
    let has_strip = room.height() >= block.max(STRIP_FROM);
    let width = room.width().min(WORDS_WIDTH + COLUMN_GAP + TEST_WIDTH);
    // In a small window all three give way alike.
    let share = width / (WORDS_WIDTH + COLUMN_GAP + TEST_WIDTH);
    let left = room.center().x - width / 2.0;
    if has_strip {
        let top = (room.center().y - block / 2.0).round();
        let strip = Rect::from_min_size(pos2(left, top + columns + gap), vec2(width, STRIP));
        show_strip(ui, strip, settings, since);
        room = Rect::from_min_size(pos2(room.left(), top), vec2(room.width(), columns));
    } else {
        // The window's own buttons stand over a short window's words.
        room = room.with_min_y(body.top() + tokens::HEADER_HEIGHT);
    }
    let words =
        Rect::from_min_max(pos2(left, room.top()), pos2(left + WORDS_WIDTH * share, room.bottom()));
    let test = Rect::from_min_max(
        pos2(left + width - TEST_WIDTH * share, room.top()),
        pos2(left + width, room.bottom()),
    );
    let mut asked = None;
    middle(ui, words, WORDS, |ui| {
        let (mark, _) = ui.allocate_exact_size(vec2(MARK, MARK), Sense::hover());
        ui_widgets::mark::paint(ui, mark, part(ui, since, 0.0, DRAW));
        ui.add_space(tokens::SPACE_XL);
        risen(ui, part(ui, since, WORDS_AT, RISE), |ui| asked = welcome_words(ui, settings));
    });
    middle(ui, test, "welcome test", |ui| {
        risen(ui, part(ui, since, TEST_AT, RISE), |ui| {
            recommended::language(settings, ui);
            ui.add_space(tokens::SPACE_XL);
            codecs(ui, settings);
        });
    });
    asked
}

/// `add` in the vertical middle of `room`, by the height it had a frame ago; the first frame lays
/// it out unseen.
fn middle(ui: &mut Ui, room: Rect, name: &str, add: impl FnOnce(&mut Ui)) {
    let id = ui.scope_id().with(name);
    let known: Option<f32> = ui.data(|data| data.get_temp(id));
    let top = room.top() + ((room.height() - known.unwrap_or(0.0)) / 2.0).max(0.0);
    let place = Rect::from_min_max(pos2(room.left(), top.round()), room.max);
    let mut child = ui.new_child(UiBuilder::new().id_salt(name).max_rect(place));
    if known.is_none() {
        child.set_invisible();
    }
    child.spacing_mut().item_spacing.y = 0.0;
    add(&mut child);
    let height = child.min_rect().height();
    if known != Some(height) {
        ui.data_mut(|data| data.insert_temp(id, height));
        ui.ctx().request_discard("the welcome's height");
    }
}

/// `add` faded in to `t`, the rest of [`RISE_BY`] under its place. Only the painting moves.
fn risen(ui: &mut Ui, t: f32, add: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.multiply_opacity(t);
        let shift = egui::emath::TSTransform::from_translation(vec2(0.0, (1.0 - t) * RISE_BY));
        ui.with_visual_transform(shift, add);
    });
}

fn welcome_words(ui: &mut Ui, page: &mut SettingsPage) -> Option<Asked> {
    let palette = theme::palette(ui.ctx());
    let settings = page.settings();
    let key = settings.hotkeys.binding(HotkeyAction::SaveClip);
    let title = TypeRole::Display.font_at(TITLE);
    lines(ui, t!("welcome.title"), title, palette.text_primary);
    ui.add_space(tokens::SPACE_M);
    if key.is_some() {
        let length = ui_settings::logic::lists::span_words(settings.recording.clip_length);
        // The number stays with its unit where the line breaks.
        let how = t!("welcome.how", length = length.replace(' ', "\u{a0}"));
        paragraph(ui, &how, TypeRole::Field, palette.text_secondary);
    } else {
        paragraph(ui, t!("welcome.how_unset"), TypeRole::Field, palette.text_secondary);
    }
    ui.add_space(tokens::SPACE_L);
    recommended::save_key(page, ui);
    ui.add_space(tokens::SPACE_2XL);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
        let next = Button::primary(t!("welcome.start")).show(ui).clicked();
        let skip = Button::subtle(t!("welcome.skip")).show(ui).clicked();
        if next { Some(Asked::Next) } else { skip.then_some(Asked::Skip) }
    })
    .inner
}

/// The codec test at work: a row for each codec with where its test stands.
fn codecs(ui: &mut Ui, settings: &SettingsPage) {
    let palette = theme::palette(ui.ctx());
    panel::card(ui, Some(t!("welcome.card")), |ui, rows| {
        for (codec, good_for, how) in CODECS {
            let (word, icon, ink) = match codec_test(settings, codec) {
                CodecTest::Running => (t!("welcome.testing"), None, palette.text_secondary),
                CodecTest::NotTested => {
                    (t!("welcome.not_tested"), Some(icons::CIRCLE), palette.text_secondary)
                }
                CodecTest::Found(CodecVerdict::Works) => {
                    (t!("welcome.works"), Some(icons::CHECK_CIRCLE), palette.success)
                }
                CodecTest::Found(CodecVerdict::Missing) => {
                    (t!("welcome.missing"), Some(icons::CIRCLE), palette.text_secondary)
                }
                CodecTest::Found(_) => {
                    (t!("welcome.failed"), Some(icons::WARNING), palette.warning)
                }
            };
            rows.setting(ui, (codec.label(), Some(good_for.get())), |ui| {
                info::mark(ui, codec.label(), how.get());
                let (slot, _) =
                    ui.allocate_exact_size(vec2(icons::SIZE, icons::SIZE), Sense::hover());
                match icon {
                    Some(icon) => {
                        ui_widgets::glyph::paint(ui, icon, slot.center(), icons::SIZE, ink);
                    }
                    None => buttons::spinner(ui, ui.scope_id().with(codec.label()), slot, ink),
                }
                let font = TypeRole::Control.font();
                ui.add(egui::Label::new(egui::RichText::new(word).font(font).color(ink)));
            });
        }
    });
}

/// How loud the session on the strip was at `at` (0 to 1): the quiet run of a match with two
/// fights in it, the bigger one inside the clip.
fn loudness(at: f32) -> f32 {
    let fight = |middle: f32, wide: f32| (-((at - middle) / wide).powi(2)).exp();
    let grain = ((at * 311.0).sin() * 43_758.547).fract().abs();
    let calm = 0.12 + 0.18 * grain;
    let loud = 0.45 * fight(0.2, 0.05) + 0.8 * fight(0.72, 0.07);
    (calm + loud * (0.55 + 0.45 * grain)).min(1.0)
}

/// The strip: a session's sound up to now, and the clip the key takes, from now back.
fn show_strip(ui: &Ui, strip: Rect, page: &SettingsPage, since: f64) {
    let palette = theme::palette(ui.ctx());
    let shown = part(ui, since, STRIP_AT, RISE);
    let taken = part(ui, since, CLIP_AT, CLIP_TAKES);
    let bars = strip.with_max_y(strip.top() + BARS_HEIGHT);
    let clip = bars.with_min_x(bars.right() - bars.width() * CLIP_SHARE * taken);
    let painter = ui.painter();
    if taken > 0.0 {
        let around = clip.expand2(vec2(0.0, tokens::SPACE_XS));
        painter.rect_filled(around, tokens::RADIUS_SMALL, palette.accent.gamma_multiply(0.14));
    }
    let mut x = bars.right() - BAR_STEP;
    while x >= bars.left() {
        let at = (x - bars.left()) / bars.width();
        let height = (loudness(at) * BARS_HEIGHT * shown).max(BAR);
        let bar = Rect::from_center_size(pos2(x + BAR / 2.0, bars.center().y), vec2(BAR, height));
        let ink = if x >= clip.left() { palette.accent } else { palette.edge_strong };
        painter.rect_filled(bar, tokens::RADIUS_PILL, ink.gamma_multiply(shown));
        x -= BAR_STEP;
    }
    let font = TypeRole::Small.font();
    let y = bars.bottom() + tokens::SPACE_M;
    let ink = palette.text_secondary.gamma_multiply(taken);
    let length = ui_settings::logic::lists::span_words(page.settings().recording.clip_length);
    let from = t!("welcome.clip", length);
    let left = bars.right() - bars.width() * CLIP_SHARE;
    painter.text(pos2(left, y), Align2::LEFT_TOP, from, font.clone(), ink);
    painter.text(pos2(bars.right(), y), Align2::RIGHT_TOP, t!("welcome.now"), font, ink);
}

/// `words` in `role`, wrapped to the column, read as one label.
fn paragraph(ui: &mut Ui, words: &str, role: TypeRole, ink: Color32) -> Response {
    lines(ui, words, role.font(), ink)
}

fn lines(ui: &mut Ui, words: &str, font: FontId, ink: Color32) -> Response {
    let row = (ui.available_width(), usize::MAX, Align::Min);
    let galley = wrapped(ui, words, (font, ink), row);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(rect.min, galley, ink);
    response
}

/// The side the page at `place` slides in from, in points, and when it came up.
fn way_in(ui: &Ui, place: usize) -> (f32, f64) {
    let id = ui.scope_id().with("setup page");
    let now = ui.input(|input| input.time);
    let known: Option<(usize, f32, f64)> = ui.data(|data| data.get_temp(id));
    let (_, side, since) = match known {
        Some(known) if known.0 == place => known,
        _ => {
            let is_back = known.is_some_and(|(last, ..)| last > place);
            let new = (place, if is_back { -SLIDE_BY } else { SLIDE_BY }, now);
            ui.data_mut(|data| data.insert_temp(id, new));
            new
        }
    };
    (side, since)
}

/// `add` faded in to `t`, the rest of the way `side` beside its place. Only the painting moves.
fn slid(ui: &mut Ui, (t, side): (f32, f32), add: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.multiply_opacity(t);
        let shift = egui::emath::TSTransform::from_translation(vec2((1.0 - t) * side, 0.0));
        ui.with_visual_transform(shift, add);
    });
}

/// A page of the setup in `body`: its title and what it is for, the page, scrolling where the
/// window is short, and the foot with the way on.
fn show_page(
    ui: &mut Ui,
    body: Rect,
    (step, number, count): (Step, usize, usize),
    app: &mut App,
) -> (Option<Asked>, Option<ui_settings::Action>) {
    let (above, asked) = foot(ui, body, (number + 1, count));
    let (side, since) = way_in(ui, number);
    let width = (above.width() - 2.0 * WELCOME_PAD).min(PAGE_WIDTH);
    let left = (above.center().x - width / 2.0).round();
    let (mut action, mut done) = (None, None);
    ui_widgets::within(ui, above.with_min_y(above.top() + tokens::HEADER_HEIGHT), |ui| {
        let area = ui_widgets::layout::page::area(&format!("setup {number}"));
        area.show(ui, |ui| {
            let top = ui.cursor().top();
            let place = Rect::from_min_size(pos2(left, top), vec2(width, f32::INFINITY));
            let mut page = ui.new_child(UiBuilder::new().id_salt(number).max_rect(place));
            page.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let slow = f64::from(motion::SLOW);
            let head = part(&page, since, 0.0, slow);
            slid(&mut page, (head, side), |ui| page_head(ui, step, app));
            page.add_space(tokens::SPACE_XL);
            let rest = part(&page, since, BODY_AT, slow);
            match step {
                Step::Page(which) => slid(&mut page, (rest, side), |ui| {
                    action = recommended::show(&mut app.settings, ui, which, &app.link);
                }),
                Step::Added(at) => {
                    slid(&mut page, (rest, side), |ui| done = show_added(ui, app, at));
                }
                Step::Tips => tips::show(&mut page, since + BODY_AT),
                Step::Welcome(_) => {}
            }
            page.add_space(tokens::SPACE_XL);
            let used = page.min_rect();
            ui.advance_cursor_after_rect(Rect::from_min_size(used.min, used.size()));
        });
    });
    if let Some(done) = done {
        parts::run(app, ui.ctx(), done);
    }
    (asked, action)
}

/// What the add-on at `at` asks, and what the user did with the app's own parts in it.
fn show_added(ui: &mut Ui, app: &mut App, at: usize) -> Option<parts::Done> {
    let pages = app.host.places.at(&Place::FirstStart, None);
    let added = pages.get(at)?;
    let mut parts = AppParts::new(&app.library);
    Painter::new(&app.host.places, &mut app.pictures, &mut parts)
        .with_players(&mut app.players)
        .view(ui, added, &About::None);
    Some(parts.done())
}

/// The page's title, what it is for, and for the PC the button that takes what is recommended.
fn page_head(ui: &mut Ui, step: Step, app: &mut App) {
    let palette = theme::palette(ui.ctx());
    let settings = &mut app.settings;
    let (title, words) = match step {
        Step::Page(SetupPage::Extras) => (t!("setup.extras"), t!("setup.extras_words").to_owned()),
        Step::Page(SetupPage::Games) => (t!("setup.games"), t!("setup.games_words").to_owned()),
        Step::Tips => (t!("setup.tips"), t!("setup.tips_words").to_owned()),
        Step::Added(at) => {
            let pages = app.host.places.at(&Place::FirstStart, None);
            if let Some(added) = pages.get(at) {
                let own = &added.contribution.title;
                let title = if own.is_empty() { &added.addon_name } else { own };
                lines(ui, title, TypeRole::Display.font_at(PAGE_TITLE), palette.text_primary);
            }
            return;
        }
        Step::Welcome(_) | Step::Page(SetupPage::Recording) => {
            (t!("setup.for_pc"), recommended::words(settings))
        }
    };
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    lines(ui, title, TypeRole::Display.font_at(PAGE_TITLE), palette.text_primary);
    ui.add_space(tokens::SPACE_XS);
    ui.horizontal(|ui| {
        ui.set_min_height(tokens::ROW_CONTROL);
        ui.spacing_mut().item_spacing.x = tokens::SPACE_L;
        let button = t!("setup.take");
        let is_pc = step == Step::Page(SetupPage::Recording);
        let is_offered = is_pc && !recommended::is_taken(settings);
        let taken = if is_offered { buttons::width_of(ui, button, false) } else { 0.0 };
        let room = (ui.available_width() - taken - tokens::SPACE_L).max(0.0);
        ui.allocate_ui(vec2(room, 0.0), |ui| {
            paragraph(ui, &words, TypeRole::Field, palette.text_secondary);
        });
        if is_offered && Button::secondary(button).show(ui).clicked() {
            let now = ui.input(|input| input.time);
            recommended::take_all(settings, now);
        }
    });
}

/// The foot of step `number` of `count` at the bottom of `body`: a line on its top edge that fills step by step, the
/// step's number, and the buttons. What is left above it, and what the user pressed.
fn foot(ui: &mut Ui, body: Rect, (number, count): (usize, usize)) -> (Rect, Option<Asked>) {
    let palette = theme::palette(ui.ctx());
    let height = LINE + PAD + tokens::ROW_CONTROL + PAD;
    let bar = body.with_min_y(body.bottom() - height);
    ui.painter().rect_filled(bar, 0, palette.panel);
    let track = bar.with_max_y(bar.top() + LINE);
    ui.painter().rect_filled(track, 0, palette.line);
    #[expect(clippy::cast_precision_loss, reason = "a handful of steps")]
    let done = number as f32 / count as f32;
    let done = motion::glide(ui.ctx(), ui.scope_id().with("setup line"), done, motion::SLOW);
    ui.painter().rect_filled(
        track.with_max_x(track.left() + track.width() * done),
        0,
        palette.accent,
    );

    let row = bar.with_min_y(track.bottom()).shrink2(vec2(WELCOME_PAD, 0.0));
    let is_last = number == count;
    let mut asked = None;
    let layout = Layout::right_to_left(Align::Center);
    let mut child = ui.new_child(UiBuilder::new().max_rect(row).layout(layout));
    child.spacing_mut().item_spacing.x = tokens::SPACE_S;
    let next = if is_last { t!("setup.done") } else { t!("setup.next") };
    if Button::primary(next).show(&mut child).clicked() {
        asked = Some(Asked::Next);
    }
    if Button::secondary(t!("setup.back")).show(&mut child).clicked() {
        asked = Some(Asked::Back);
    }
    if !is_last && Button::subtle(t!("setup.skip")).show(&mut child).clicked() {
        asked = Some(Asked::Skip);
    }
    let count = t!("setup.step", step = number, count = count);
    let ink = palette.text_secondary;
    let galley = ui_theme::text::line(ui, &count, TypeRole::Body.font(), ink, f32::INFINITY);
    let at = pos2(row.left(), row.center().y - galley.size().y / 2.0);
    let place = Rect::from_min_size(at, galley.size());
    let response = ui.interact(place, ui.scope_id().with("setup step"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &count));
    ui.painter().galley(at, galley, ink);
    (body.with_max_y(bar.top()), asked)
}

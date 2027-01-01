//! The export card: one card at the window's lower right on every page, drawn in the free rect
//! toasts are drawn in (UL-14), with the toasts above it. It names the clip, the preset, the step,
//! the percent and the time left; opened, the queue behind it; done, the file and the ways to hand
//! it over; failed, the sentence and the way out (UW-01).
//!
//! The card draws a plain model ([`JobCard`]): words the queue already formatted (the clip's
//! title, the step, the time left, the sizes), a fraction and the card's own enums, so it does
//! not depend on the export types of `bsp-model` and holds no state: whether the queue is opened
//! is the model's, and every click comes back as an [`Act`] for the caller. [`lines`] turns a
//! model into the lines drawn, a plain function the tests read without egui.
//!
//! The look (`.xc`): 360 wide (the popover width), the control fill with the 1 px edge and 10 px
//! corners, 14 px inside (12 at the foot), 8 between lines; the title 13/600 with the 24 px chevron
//! and close buttons, the clip in the tertiary ink and the preset in the secondary one, a 4 px bar
//! in the accent (the faint ink while it waits), the step and the percent in 12 px secondary words,
//! the queue as 28 px rows, the buttons 28 px with the first one primary. It asks for no repaint:
//! the caller repaints when the queue changes.

use std::borrow::Cow;
use std::sync::Arc;

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{
    Align, Area, Color32, Context, Galley, Id, Layout, Order, Rect, Response, Sense, Stroke, Ui,
    WidgetInfo, pos2, vec2,
};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons, style};

use crate::controls::buttons::Button;
use crate::elide;

/// The card's width: the popover's 360 (`.xc`).
pub const CARD_WIDTH: f32 = tokens::POPOVER_WIDTH;
/// Inside the edge (14, 12 at the foot), between lines, and to the free rect's edges.
const PADDING: f32 = tokens::GAP_14;
const PADDING_FOOT: f32 = tokens::SPACE_M;
const GAP: f32 = tokens::SPACE_S;
const EDGE: f32 = tokens::SPACE_L;
/// The top row's buttons (24), the bar (4), a queue row (28), the foot's buttons (28) and the
/// room above them (2).
const TOP: f32 = 24.0;
const BAR: f32 = tokens::TRACK_THICKNESS;
const ROW: f32 = tokens::CONTROL_HEIGHT_SMALL;
const FOOT: f32 = tokens::CONTROL_HEIGHT_SMALL;
const FOOT_LEAD: f32 = tokens::SPACE_2XS;
/// The line between the running export and the queue (`.msep`: 4 above and below it).
const SEPARATOR: f32 = 2.0 * tokens::SPACE_XS + 1.0;
/// At most this many buttons stand in the foot.
const MAX_WAYS: usize = 3;

/// What the card shows: one state of the export queue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JobCard<'a> {
    /// An export runs.
    Running(Running<'a>),
    /// The running export waits while a game is in front.
    Waiting(Waiting<'a>),
    /// The queue ran empty after one export.
    Done(Done<'a>),
    /// The queue ran empty after more than one, maybe with failures.
    Batch(Batch<'a>),
    /// The one export failed.
    Failed(Failed<'a>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Running<'a> {
    /// The running export's place in the batch and the batch's size: "Exporting 2 of 5"; one
    /// alone is "Exporting".
    pub at: usize,
    pub of: usize,
    pub clip: &'a str,
    pub preset: &'a str,
    /// The step in words: "Reading", "Encoding 720p60 at 3.1 Mbit/s", "Encoding again to fit
    /// 20 MB", "Writing".
    pub step: &'a str,
    /// Done of the running export, 0 to 1.
    pub fraction: f32,
    /// The time left in words ("0:18"), once the queue can tell.
    pub left: Option<&'a str>,
    /// The batch's other exports, in order: what the chevron opens.
    pub queue: &'a [QueueRow<'a>],
    pub is_open: bool,
}

/// One export of the queue but the running one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QueueRow<'a> {
    pub clip: &'a str,
    pub state: RowState<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RowState<'a> {
    /// Made, with its size in words ("18.9 MB").
    Done(&'a str),
    Waiting,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Waiting<'a> {
    pub clip: &'a str,
    pub preset: &'a str,
    /// The game in front ("THE FINALS").
    pub game: &'a str,
    pub fraction: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Done<'a> {
    /// The new file's name.
    pub file: &'a str,
    /// What it became: "720p60, 18.9 MB".
    pub result: &'a str,
    /// How long it took: "0:41".
    pub took: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Batch<'a> {
    /// How many exports the batch asked for.
    pub count: usize,
    pub preset: &'a str,
    /// The made files' sizes together: "93 MB".
    pub total: &'a str,
    pub took: &'a str,
    pub failures: &'a [Failure<'a>],
}

/// One export of a batch that failed: its clip, the sentence and its ways out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Failure<'a> {
    pub clip: &'a str,
    pub sentence: &'a str,
    pub ways: &'a [Act],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Failed<'a> {
    /// The plain sentence (UW-03): "The drive of the Exports folder is full. Nothing was left
    /// behind."
    pub sentence: &'a str,
    /// Its ways out, the first one primary.
    pub ways: &'a [Act],
}

/// What the user took on the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    ShowInFolder,
    CopyFile,
    CopyFiles,
    OpenInTrim,
    EditPreset,
    TryAgain,
    OpenFolder,
    ChangeFolder,
    CancelAll,
    /// The X of a running or waiting export: cancels it.
    Cancel,
    /// The X of a done or failed card.
    Close,
    /// The chevron: opens or closes the queue.
    ToggleQueue,
}

impl Act {
    pub fn label(self) -> &'static str {
        match self {
            Self::ShowInFolder => t!("job.act.show_in_folder"),
            Self::CopyFile => t!("job.act.copy_file"),
            Self::CopyFiles => t!("job.act.copy_files"),
            Self::OpenInTrim => t!("job.act.open_in_trim"),
            Self::EditPreset => t!("job.act.edit_preset"),
            Self::TryAgain => t!("job.act.try_again"),
            Self::OpenFolder => t!("job.act.open_folder"),
            Self::ChangeFolder => t!("job.act.change_folder"),
            Self::CancelAll => t!("job.act.cancel_all"),
            Self::Cancel => t!("job.act.cancel"),
            Self::Close => t!("job.act.close"),
            Self::ToggleQueue => t!("job.act.show_queue"),
        }
    }
}

/// The mark before a title or a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Paused,
    Done,
    Warning,
    Error,
}

/// The lines one card state draws, top to bottom ([`lines`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Lines<'a> {
    pub mark: Option<Mark>,
    pub title: Cow<'a, str>,
    /// The chevron: whether the queue can open, and whether it is open.
    pub chevron: Option<bool>,
    /// What the X does.
    pub close: Act,
    /// The clip (or the file) on the left, the preset on the right.
    pub what: Option<(&'a str, &'a str)>,
    /// The bar's fraction, and whether it rests (waits).
    pub bar: Option<(f32, bool)>,
    pub meta: Option<(Cow<'a, str>, Cow<'a, str>)>,
    /// The queue's rows: mark, clip, the words on the right.
    pub rows: Vec<(Option<Mark>, &'a str, &'a str)>,
    /// Sentences that wrap, each with its mark.
    pub notes: Vec<(Option<Mark>, Cow<'a, str>)>,
    /// The foot's buttons, the first primary unless it is Cancel all.
    pub ways: Vec<Act>,
}

/// The lines `card` draws (module doc).
pub fn lines<'a>(card: &JobCard<'a>) -> Lines<'a> {
    match *card {
        JobCard::Running(running) => running_lines(&running),
        JobCard::Waiting(waiting) => Lines {
            mark: Some(Mark::Paused),
            close: Act::Cancel,
            what: Some((waiting.clip, waiting.preset)),
            bar: Some((waiting.fraction, true)),
            meta: Some((
                Cow::Owned(t!("job.paused.until", game = waiting.game)),
                Cow::Owned(percent(waiting.fraction)),
            )),
            ..Lines::titled(Cow::Borrowed(t!("job.paused.title")))
        },
        JobCard::Done(done) => Lines {
            mark: Some(Mark::Done),
            what: Some((done.file, "")),
            meta: Some((Cow::Borrowed(done.result), Cow::Owned(t!("job.took", took = done.took)))),
            ways: vec![Act::ShowInFolder, Act::CopyFile],
            ..Lines::titled(Cow::Borrowed(t!("job.done")))
        },
        JobCard::Batch(batch) => batch_lines(&batch),
        JobCard::Failed(failed) => Lines {
            mark: Some(Mark::Error),
            notes: vec![(None, Cow::Borrowed(failed.sentence))],
            ways: foot(failed.ways.iter().copied()),
            ..Lines::titled(Cow::Borrowed(t!("job.failed")))
        },
    }
}

impl<'a> Lines<'a> {
    /// A card with only its title and a Close.
    const fn titled(title: Cow<'a, str>) -> Self {
        Self {
            mark: None,
            title,
            chevron: None,
            close: Act::Close,
            what: None,
            bar: None,
            meta: None,
            rows: Vec::new(),
            notes: Vec::new(),
            ways: Vec::new(),
        }
    }
}

fn running_lines<'a>(running: &Running<'a>) -> Lines<'a> {
    let title = if running.of > 1 {
        Cow::Owned(t!("job.running.batch", at = running.at, of = running.of))
    } else {
        Cow::Borrowed(t!("job.running.one"))
    };
    let progress = match running.left {
        Some(left) => t!("job.running.left", percent = percent(running.fraction), left),
        None => percent(running.fraction),
    };
    let has_queue = !running.queue.is_empty();
    let is_open = has_queue && running.is_open;
    Lines {
        chevron: has_queue.then_some(is_open),
        close: Act::Cancel,
        what: Some((running.clip, running.preset)),
        bar: Some((running.fraction, false)),
        meta: Some((Cow::Borrowed(running.step), Cow::Owned(progress))),
        rows: if is_open { running.queue.iter().map(queue_row).collect() } else { Vec::new() },
        ways: if is_open { vec![Act::CancelAll] } else { Vec::new() },
        ..Lines::titled(title)
    }
}

fn batch_lines<'a>(batch: &Batch<'a>) -> Lines<'a> {
    if batch.failures.is_empty() {
        return Lines {
            mark: Some(Mark::Done),
            meta: Some((
                Cow::Owned(t!("job.batch.total", preset = batch.preset, total = batch.total)),
                Cow::Owned(t!("job.took", took = batch.took)),
            )),
            ways: vec![Act::ShowInFolder, Act::CopyFiles],
            ..Lines::titled(Cow::Owned(t!("job.batch.done", count = batch.count)))
        };
    }
    let made = batch.count.saturating_sub(batch.failures.len());
    let notes = batch.failures.iter().map(|failure| {
        (Some(Mark::Error), Cow::Owned(format!("{}: {}", failure.clip, failure.sentence)))
    });
    let ways = batch.failures.iter().flat_map(|failure| failure.ways.iter().copied());
    Lines {
        mark: Some(Mark::Warning),
        notes: notes.collect(),
        ways: foot(std::iter::once(Act::ShowInFolder).chain(ways)),
        ..Lines::titled(Cow::Owned(t!("job.batch.some", made, count = batch.count)))
    }
}

/// "63 %": the whole percent done, never 100 before the end.
fn percent(fraction: f32) -> String {
    let whole = (fraction.clamp(0.0, 1.0) * 100.0).floor();
    format!("{whole:.0}\u{a0}%")
}

fn queue_row<'a>(row: &QueueRow<'a>) -> (Option<Mark>, &'a str, &'a str) {
    match row.state {
        RowState::Done(size) => (Some(Mark::Done), row.clip, size),
        RowState::Waiting => (None, row.clip, t!("job.row.waiting")),
        RowState::Failed => (Some(Mark::Error), row.clip, t!("job.row.failed")),
    }
}

/// The foot's buttons: each way once, in order, at most three.
fn foot(ways: impl Iterator<Item = Act>) -> Vec<Act> {
    let mut chosen = Vec::with_capacity(MAX_WAYS);
    for way in ways {
        if chosen.len() < MAX_WAYS && !chosen.contains(&way) {
            chosen.push(way);
        }
    }
    chosen
}

/// What [`show`] drew: the card's rect (the toasts stand above it) and what the user took.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub rect: Rect,
    pub act: Option<Act>,
}

/// The card at the lower right of `free`; nothing when `free` is too narrow for it.
pub fn show(ctx: &Context, card: &JobCard<'_>, free: Rect) -> Shown {
    show_lines(ctx, t!("job.name"), &lines(card), free)
}

/// A card of `lines` at the lower right of `free`, named `name` for a screen reader: the export
/// card's look for another kind of job (the re-encodes). Each name is a card of its own, so two
/// cards stand one above the other.
pub fn show_lines(ctx: &Context, name: &str, lines: &Lines<'_>, free: Rect) -> Shown {
    let width = CARD_WIDTH.min(free.width() - 2.0 * EDGE);
    if width <= 0.0 {
        return Shown { rect: Rect::NOTHING, act: None };
    }
    let palette = theme::palette(ctx);
    let inner = width - 2.0 * PADDING;
    let notes: Vec<Arc<Galley>> =
        lines.notes.iter().map(|(mark, words)| note_galley(ctx, words, *mark, inner)).collect();
    let height = height(lines, &notes);
    let rect = Rect::from_min_size(
        pos2(free.right() - EDGE - width, free.bottom() - EDGE - height),
        vec2(width, height),
    );
    let id = card_id(name);
    let mut act = None;
    Area::new(id).order(Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
        let (frame, response) = ui.allocate_exact_size(rect.size(), Sense::hover());
        // The region's name; its lines carry the words.
        response.widget_info(|| WidgetInfo::labeled(Role::Status, true, name));
        ui.painter().add(style::popup_shape(&palette, frame));
        act = draw(ui, (frame, id), lines, &notes, &palette);
    });
    Shown { rect, act }
}

fn note_galley(ctx: &Context, words: &str, mark: Option<Mark>, inner: f32) -> Arc<Galley> {
    let room = if mark.is_some() { inner - tokens::ICON_SMALL - GAP } else { inner };
    let ink = theme::palette(ctx).text_strong;
    ctx.fonts_mut(|fonts| fonts.layout(words.to_owned(), TypeRole::Body.font(), ink, room.max(0.0)))
}

/// The card's own id: one card of each name stands in the window.
fn card_id(name: &str) -> Id {
    Id::unique("ui-widgets job card").with(name)
}

/// The card's height: its lines with the gaps between them and its padding.
fn height(lines: &Lines<'_>, notes: &[Arc<Galley>]) -> f32 {
    let mut blocks = vec![TOP];
    if lines.what.is_some() {
        blocks.push(TypeRole::Body.line_height());
    }
    if lines.bar.is_some() {
        blocks.push(BAR);
    }
    if lines.meta.is_some() {
        blocks.push(TypeRole::Small.line_height());
    }
    if !lines.rows.is_empty() {
        blocks.push(SEPARATOR);
        blocks.extend(lines.rows.iter().map(|_| ROW));
    }
    blocks.extend(notes.iter().map(|galley| galley.size().y + 2.0 * tokens::SPACE_2XS));
    if !lines.ways.is_empty() {
        blocks.push(FOOT_LEAD + FOOT);
    }
    let gaps = GAP * f32::from(u16::try_from(blocks.len().saturating_sub(1)).unwrap_or(u16::MAX));
    PADDING + blocks.iter().sum::<f32>() + gaps + PADDING_FOOT
}

/// Draws the lines into `frame`, top to bottom; what the user took.
fn draw(
    ui: &mut Ui,
    (frame, card): (Rect, Id),
    lines: &Lines<'_>,
    notes: &[Arc<Galley>],
    palette: &Palette,
) -> Option<Act> {
    let id = card.with("lines");
    let inner = Rect::from_min_max(
        frame.min + vec2(PADDING, PADDING),
        frame.max - vec2(PADDING, PADDING_FOOT),
    );
    let mut top = inner.top();
    let mut take = |height: f32| {
        let band = Rect::from_min_max(pos2(inner.left(), top), pos2(inner.right(), top + height));
        top += height + GAP;
        band
    };
    let mut act = top_row(ui, (take(TOP), card), lines, palette);
    if let Some((clip, preset)) = lines.what {
        let band = take(TypeRole::Body.line_height());
        two_words(ui, (band, id.with("what")), (clip, preset), TypeRole::Body, palette);
    }
    if let Some((fraction, rests)) = lines.bar {
        bar(ui, (take(BAR), card), fraction, rests, palette);
    }
    if let Some((left, right)) = &lines.meta {
        let band = take(TypeRole::Small.line_height());
        two_words(ui, (band, id.with("meta")), (left, right), TypeRole::Small, palette);
    }
    if !lines.rows.is_empty() {
        let line = take(SEPARATOR);
        ui.painter().hline(line.x_range(), line.center().y, Stroke::new(1.0, palette.edge));
        for (index, (mark, clip, right)) in lines.rows.iter().enumerate() {
            let band = take(ROW);
            queue_line(ui, (band, id.with(("row", index))), (*mark, clip, right), palette);
        }
    }
    for (index, (galley, (mark, words))) in notes.iter().zip(&lines.notes).enumerate() {
        let band = take(galley.size().y + 2.0 * tokens::SPACE_2XS);
        note(ui, (band, id.with(("note", index))), (galley, *mark, words), palette);
    }
    if !lines.ways.is_empty() {
        let band = take(FOOT_LEAD + FOOT);
        let foot = Rect::from_min_max(pos2(band.left(), band.bottom() - FOOT), band.max);
        act = act.or(foot_row(ui, foot, &lines.ways));
    }
    act
}

fn mark_glyph(mark: Mark, palette: &Palette) -> (icons::Icon, f32, Color32) {
    match mark {
        Mark::Paused => (icons::PAUSE, tokens::ICON_SMALL, palette.text_secondary),
        Mark::Done => (icons::CHECK, tokens::ICON, palette.success),
        Mark::Warning => (icons::WARNING, tokens::ICON, palette.warning),
        Mark::Error => (icons::WARNING, tokens::ICON, palette.error),
    }
}

/// The mark, the title, the chevron and the X.
fn top_row(
    ui: &mut Ui,
    (band, card): (Rect, Id),
    lines: &Lines<'_>,
    palette: &Palette,
) -> Option<Act> {
    let mut act = None;
    let mut right = band.right();
    let close = Rect::from_min_max(pos2(right - TOP, band.top()), pos2(right, band.bottom()));
    if mini_button(ui, (close, card.with("close")), icons::X, lines.close.label()).clicked() {
        act = Some(lines.close);
    }
    right = close.left() - GAP;
    if let Some(is_open) = lines.chevron {
        let chevron = Rect::from_min_max(pos2(right - TOP, band.top()), pos2(right, band.bottom()));
        let (icon, name) = if is_open {
            (icons::CARET_DOWN, t!("job.act.hide_queue"))
        } else {
            (icons::CARET_UP, Act::ToggleQueue.label())
        };
        if mini_button(ui, (chevron, card.with("chevron")), icon, name).clicked() {
            act = Some(Act::ToggleQueue);
        }
        right = chevron.left() - GAP;
    }
    let mut left = band.left();
    if let Some(mark) = lines.mark {
        let (icon, size, color) = mark_glyph(mark, palette);
        crate::glyph::paint(ui, icon, pos2(left + size / 2.0, band.center().y), size, color);
        left += size + GAP;
    }
    let title = Rect::from_min_max(pos2(left, band.top()), pos2(right, band.bottom()));
    let words = (lines.title.as_ref(), TypeRole::Group.font(), palette.text_primary);
    elide::in_rect(ui, title, card.with("title"), words, Align::Min);
    act
}

/// A line of two words: the left one cut to what the right one leaves.
fn two_words(
    ui: &Ui,
    (band, id): (Rect, Id),
    (left, right): (&str, &str),
    role: TypeRole,
    palette: &Palette,
) {
    let (left_ink, right_ink) = match role {
        TypeRole::Body => (palette.text_strong, palette.text_secondary),
        _ => (palette.text_secondary, palette.text_secondary),
    };
    let right_width = if right.is_empty() { 0.0 } else { elide::width(ui, right, role.font()) };
    let split = band.right() - right_width - if right.is_empty() { 0.0 } else { tokens::SPACE_M };
    let left_part = Rect::from_min_max(band.min, pos2(split, band.bottom()));
    // A line that waits for its words keeps its place and names nothing to a screen reader.
    if !left.is_empty() {
        elide::in_rect(ui, left_part, id.with("left"), (left, role.font(), left_ink), Align::Min);
    }
    if !right.is_empty() {
        let right_part = Rect::from_min_max(pos2(band.right() - right_width, band.top()), band.max);
        elide::in_rect(
            ui,
            right_part,
            id.with("right"),
            (right, role.font(), right_ink),
            Align::Max,
        );
    }
}

fn bar(ui: &Ui, (band, card): (Rect, Id), fraction: f32, rests: bool, palette: &Palette) {
    let shown = fraction.clamp(0.0, 1.0);
    let response = ui.interact(band, card.with("bar"), Sense::hover());
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ProgressIndicator, true, t!("job.progress"));
        info.value = Some(f64::from(shown) * 100.0);
        info
    });
    let radius = tokens::RADIUS_PILL;
    ui.painter().rect_filled(band, radius, palette.line_strong);
    let fill = if rests { palette.text_faint } else { palette.accent };
    let done =
        Rect::from_min_max(band.min, pos2(band.left() + band.width() * shown, band.bottom()));
    ui.painter().rect_filled(done, radius, fill);
}

fn queue_line(
    ui: &Ui,
    (band, id): (Rect, Id),
    (mark, clip, right): (Option<Mark>, &str, &str),
    palette: &Palette,
) {
    let slot = tokens::ICON_SMALL;
    if let Some(mark) = mark {
        let (icon, _, color) = mark_glyph(mark, palette);
        crate::glyph::paint(ui, icon, pos2(band.left() + slot / 2.0, band.center().y), slot, color);
    }
    let words = Rect::from_min_max(pos2(band.left() + slot + GAP, band.top()), band.max);
    let font = TypeRole::Small.font();
    let right_width = elide::width(ui, right, font.clone());
    let split = words.right() - right_width - GAP;
    let clip_part = Rect::from_min_max(words.min, pos2(split, words.bottom()));
    elide::in_rect(
        ui,
        clip_part,
        id.with("clip"),
        (clip, font.clone(), palette.text_strong),
        Align::Min,
    );
    let right_part = Rect::from_min_max(pos2(words.right() - right_width, words.top()), words.max);
    elide::in_rect(
        ui,
        right_part,
        id.with("state"),
        (right, font, palette.text_secondary),
        Align::Max,
    );
}

/// A wrapped sentence with its mark before its first line.
fn note(
    ui: &Ui,
    (band, id): (Rect, Id),
    (galley, mark, words): (&Arc<Galley>, Option<Mark>, &str),
    palette: &Palette,
) {
    let top = band.top() + tokens::SPACE_2XS;
    let mut left = band.left();
    if let Some(mark) = mark {
        let slot = tokens::ICON_SMALL;
        let (icon, _, color) = mark_glyph(mark, palette);
        let first_line = TypeRole::Body.line_height();
        crate::glyph::paint(ui, icon, pos2(left + slot / 2.0, top + first_line / 2.0), slot, color);
        left += slot + GAP;
    }
    let at = Rect::from_min_size(pos2(left, top), galley.size());
    let response = ui.interact(at, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(at.min, Arc::clone(galley), palette.text_strong);
}

/// The foot's buttons in a row, the first primary unless it is Cancel all.
fn foot_row(ui: &mut Ui, foot: Rect, ways: &[Act]) -> Option<Act> {
    crate::within(ui, foot, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            let mut clicked = None;
            for (index, way) in ways.iter().enumerate() {
                let is_primary = index == 0 && *way != Act::CancelAll;
                let button = if is_primary {
                    Button::primary(way.label())
                } else {
                    Button::secondary(way.label()).outlined()
                };
                if button.small().show(ui).clicked() {
                    clicked = Some(*way);
                }
            }
            clicked
        })
        .inner
    })
}

/// The card's 24 px icon button (`.ib` in its head): the 12 px icon in the secondary ink, the
/// raised fill on hover, `name` as its name and tooltip; `id` its own in the card.
fn mini_button(ui: &mut Ui, (rect, id): (Rect, Id), icon: icons::Icon, name: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let lit = response.hovered() || response.has_focus();
    if lit {
        ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, palette.raise);
    }
    let ink = if lit { palette.text_primary } else { palette.text_secondary };
    crate::glyph::paint(ui, icon, rect.center(), tokens::ICON_SMALL, ink);
    crate::focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    response.on_hover_text(name)
}

#[cfg(test)]
#[path = "job_card_tests.rs"]
mod tests;

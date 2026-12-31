//! The line over a group of clips. Every game's has this one form: its picture, its title, a quiet
//! line about it, short words with a dot in their tone ("Victory"), small pictures, and a small
//! drawing at the end of its row. It is as wide as its group's tiles, so what has no room goes: the
//! small pictures first, then the drawing, then the end of the line, last the end of the title;
//! under the pointer the tooltip says all of its words.
//!
//! What it says is about the clips under it: where a filter or a sitting leaves some of a group,
//! the add-on is asked about those ([`Said`]).
//!
//! A heading with a menu shows the three dots at its end under the pointer, before the drawing so
//! that one stays where it is, and opens it there or on a right click.

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::drawing::Drawing;
use backspin_contract::link::About;
use backspin_contract::place::{self, Badge, Content, Heading, NamedPicture};
use backspin_contract::view::{Picture, Tone};
use egui::accesskit::Role;
use egui::load::SizedTexture;
use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Image, Rect, Response, Sense, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons};
use ui_view::drawing;
use ui_view::{Added, Pictures, Places, Shown};

use crate::logic::groups::Group;

/// The line's height: its picture's.
pub const HEIGHT: f32 = 22.0;
/// Between the title, the line and the short words; from the picture to the title.
const GAP: f32 = tokens::GAP_10;
const PICTURE_GAP: f32 = tokens::SPACE_S;
/// The small pictures at the end, and the room between them.
const SMALL: f32 = 20.0;
const SMALL_GAP: f32 = tokens::SPACE_2XS;
/// The dot before a short word, in its tone.
pub(in crate::ui) const DOT: f32 = 6.0;
const DOT_GAP: f32 = 5.0;
/// A line shorter than this says nothing: it goes whole.
const LEAST_LINE: f32 = 48.0;
/// The drawing at the end: one row's height and a little over the line, which has the room.
const DRAWING: Vec2 = vec2(96.0, 24.0);
/// The menu's button.
const MORE: f32 = HEIGHT;

/// What an add-on says over some clips of a group.
pub(in crate::ui) struct Said {
    pub added: Rc<Added>,
    /// What the add-on was asked about: its game, or these clips.
    pub about: About,
    content: Arc<Content>,
    at: usize,
    /// It is of the whole group and only these clips stand here; what is true of the group's name
    /// holds, its figures may not.
    is_of_all: bool,
}

impl Said {
    /// The words over `clips` of `group`. Where they are not all of it the add-on is asked about
    /// them alone (`Place::Wall`); until it answers only what names the group stands there.
    pub fn over(
        places: Option<&Places>,
        group: &Group,
        clips: impl Fn() -> Vec<ClipId>,
        count: usize,
    ) -> Self {
        let whole = Self {
            added: Rc::clone(&group.added),
            about: About::Library(group.game().to_owned()),
            content: group.content(),
            at: group.at(),
            is_of_all: count < group.own().clips.len(),
        };
        let Some(places) = places.filter(|_| whole.is_of_all) else { return whole };
        let about = About::Clips(clips());
        let Some(content) = places.show(&group.added, about.clone()) else { return whole };
        let Content::Groups(groups) = &*content else { return whole };
        let at = groups.iter().position(|own| own.key == group.own().key);
        let Some(at) = at else { return whole };
        Self { about, content: Arc::clone(&content), at, is_of_all: false, ..whole }
    }

    pub fn group(&self) -> Option<&place::Group> {
        match &*self.content {
            Content::Groups(groups) => groups.get(self.at),
            _ => None,
        }
    }

    pub fn is_of_all(&self) -> bool {
        self.is_of_all
    }

    pub fn heading(&self) -> Cow<'_, Heading> {
        match self.group() {
            Some(own) if self.is_of_all => Cow::Owned(Heading {
                title: own.heading.title.clone(),
                picture: own.heading.picture.clone(),
                ..Heading::default()
            }),
            Some(own) => Cow::Borrowed(&own.heading),
            None => Cow::Owned(Heading::default()),
        }
    }
}

/// What a heading says: the add-on's words and what the wall adds, the two days of a group over
/// midnight.
pub(in crate::ui) struct Words<'a> {
    pub addon: &'a str,
    pub heading: &'a Heading,
    pub days: Option<&'a str>,
    /// "3 clips", for a screen reader.
    pub count: &'a str,
    pub has_menu: bool,
}

/// The colour a tone has as a dot or an icon; none for one that says nothing.
pub(in crate::ui) fn tone(tone: Tone, palette: &Palette) -> Option<Color32> {
    match tone {
        Tone::Neutral => None,
        Tone::Accent => Some(palette.accent),
        Tone::Good => Some(palette.success),
        Tone::Warning => Some(palette.warning),
        Tone::Bad => Some(palette.error),
    }
}

/// All of a heading in one sentence: the tooltip of a cut one and a screen reader's words.
pub(in crate::ui) fn sentence(heading: &Heading, days: Option<&str>) -> String {
    let mut said = heading.title.clone();
    let chips = heading.chips.iter().map(|chip| chip.text.as_str());
    let pictures = heading.pictures.iter().map(|own| own.name.as_str());
    let parts = days.into_iter().chain([heading.line.as_str()]).chain(chips).chain(pictures);
    for part in parts.filter(|part| !part.is_empty()) {
        said.push_str(", ");
        said.push_str(part);
    }
    said
}

/// Paints `picture` of `addon` into `rect` with `radius`; whether there is one.
pub(in crate::ui) fn paint_picture(
    ui: &Ui,
    pictures: &mut dyn Pictures,
    (addon, picture): (&str, &Picture),
    (rect, radius): (Rect, u8),
) -> bool {
    match pictures.picture(ui.ctx(), addon, picture, rect.size()) {
        Shown::Ready(texture, size) => {
            Image::from_texture(SizedTexture::new(texture, size))
                .uv(crate::ui::picture::cover(size, rect.size()))
                .corner_radius(CornerRadius::same(radius))
                .paint_at(ui, rect);
            true
        }
        Shown::Loading => {
            let fill = theme::palette(ui.ctx()).control;
            ui.painter().rect_filled(rect, radius, fill);
            true
        }
        Shown::Missing => false,
    }
}

/// The first letters of `title` in a circle, where there is no picture of it.
fn initials(ui: &Ui, rect: Rect, title: &str) {
    let palette = theme::palette(ui.ctx());
    let letters: String =
        title.split_whitespace().filter_map(|word| word.chars().next()).take(2).collect();
    ui.painter().rect_filled(rect, tokens::RADIUS_PILL, palette.control);
    let font = TypeRole::Section.font_at(10.0);
    let ink = palette.text_secondary;
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, letters.to_uppercase(), font, ink);
}

/// Draws the heading of a group into `rect` under `id`; the response of the whole line, and that of
/// its menu button while it shows.
pub(in crate::ui) fn show(
    ui: &Ui,
    (id, rect): (Id, Rect),
    words: &Words<'_>,
    pictures: Option<&mut (dyn Pictures + '_)>,
) -> (Response, Option<Response>) {
    let heading = words.heading;
    let sense = if words.has_menu { Sense::CLICK } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| {
        let said = sentence(heading, words.days);
        WidgetInfo::labeled(Role::Label, true, format!("{said}, {}", words.count))
    });
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(Role::Heading);
        node.set_label(format!("{}, {}", sentence(heading, words.days), words.count));
    });
    if !ui.is_rect_visible(rect) {
        return (response, None);
    }
    let is_open = ui_widgets::controls::menu::is_open(ui, &response);
    let has_more = words.has_menu && (ui.rect_contains_pointer(rect) || is_open);
    let mut pictures = pictures;
    let mut room = rect;
    if let Some(drawing) = drawing_of(ui, rect, words) {
        let at =
            Rect::from_center_size(pos2(rect.right() - DRAWING.x / 2.0, rect.center().y), DRAWING);
        if let Some(pictures) = pictures.as_deref_mut() {
            let palette = &theme::palette(ui.ctx());
            let mut ink = drawing::Ink::new(palette, words.addon, pictures);
            drawing::paint(ui.painter(), at, drawing, &mut ink);
        }
        room.max.x = at.left() - GAP;
    }
    let more = has_more.then(|| {
        let at = Rect::from_min_size(pos2(room.right() - MORE, rect.top()), Vec2::splat(MORE));
        room.max.x = at.left() - GAP;
        more(ui, id, at, is_open)
    });
    let is_cut = line(ui, room, words, pictures);
    if is_cut && !is_open {
        return (response.on_hover_text(sentence(heading, words.days)), more);
    }
    (response, more)
}

/// The heading's drawing where its row has the room for it beside the picture, the title, the line
/// and the short words.
fn drawing_of<'a>(ui: &Ui, rect: Rect, words: &Words<'a>) -> Option<&'a Drawing> {
    let drawing = words.heading.drawing.as_ref()?;
    let wants = Wants::of(ui, words);
    // With the button's room, so the drawing does not go when the pointer comes.
    let more = if words.has_menu { MORE + GAP } else { 0.0 };
    let has_room = wants.left + wants.title + wants.line + wants.chips + DRAWING.x + GAP + more
        <= rect.width();
    has_room.then_some(drawing)
}

/// The words beside the title, with the days the wall adds.
fn line_of(words: &Words<'_>) -> String {
    let line = &words.heading.line;
    match words.days {
        Some(days) if line.is_empty() => days.to_owned(),
        Some(days) => format!("{days}, {line}"),
        None => line.clone(),
    }
}

/// How wide the parts of a heading are when nothing is cut.
struct Wants {
    /// From the start to the title.
    left: f32,
    title: f32,
    line: f32,
    chips: f32,
}

impl Wants {
    fn of(ui: &Ui, words: &Words<'_>) -> Self {
        let whole = |words: &str, role: TypeRole| ui_widgets::elide::width(ui, words, role.font());
        let heading = words.heading;
        let line = line_of(words);
        Self {
            left: if heading.picture.is_some() { HEIGHT + PICTURE_GAP } else { 0.0 },
            title: whole(&heading.title, TypeRole::Group),
            line: if line.is_empty() { 0.0 } else { whole(&line, TypeRole::Body) + GAP },
            chips: heading.chips.iter().map(|chip| chip_width(ui, chip) + GAP).sum(),
        }
    }
}

fn more(ui: &Ui, id: Id, rect: Rect, is_open: bool) -> Response {
    let palette = theme::palette(ui.ctx());
    let response = ui.interact(rect, id.with("more"), Sense::CLICK);
    let name = bsp_i18n::t!("group.more");
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let plain = if is_open { palette.raise } else { Color32::TRANSPARENT };
    let fill = ui_widgets::layout::row::state_fill(ui, &response, plain);
    ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, fill);
    let ink = palette.text_secondary;
    ui_widgets::glyph::paint(ui, icons::DOTS_THREE, rect.center(), tokens::ICON, ink);
    response
}

/// Paints the heading's parts into `rect` (module doc); whether something had no room.
fn line(
    ui: &Ui,
    rect: Rect,
    words: &Words<'_>,
    pictures: Option<&mut (dyn Pictures + '_)>,
) -> bool {
    let palette = theme::palette(ui.ctx());
    let (heading, addon) = (words.heading, words.addon);
    let mut left = rect.left();
    let middle = rect.center().y;
    let mut pictures = pictures;
    if let Some(picture) = &heading.picture {
        let at = Rect::from_min_size(rect.min, Vec2::splat(HEIGHT));
        let has_one = pictures.as_deref_mut().is_some_and(|pictures| {
            paint_picture(ui, pictures, (addon, picture), (at, tokens::RADIUS_PILL))
        });
        if !has_one {
            initials(ui, at, &heading.title);
        }
        left = at.right() + PICTURE_GAP;
    }
    // The short words keep their room; the title and its line share the rest.
    let Wants { title: title_wants, line: line_wants, chips: chips_width, .. } =
        Wants::of(ui, words);
    let small = heading.pictures.len();
    let small_width = crate::ui::layout::float(small) * (SMALL + SMALL_GAP);
    let line = line_of(words);
    let mut free = rect.right() - left - chips_width;
    let has_small = small > 0 && free - title_wants - line_wants >= small_width + GAP;
    if has_small {
        free -= small_width + GAP;
    }
    let mut is_cut = small > 0 && !has_small;
    let title_room = title_wants.min(free.max(0.0));
    is_cut |= title_room + 0.5 < title_wants;
    let title = text::line(
        ui,
        &heading.title,
        TypeRole::Group.font(),
        palette.text_primary,
        title_room + 0.5,
    );
    let at = |height: f32, x: f32| pos2(x, middle - height / 2.0);
    let title_width = title.size().x;
    ui.painter().galley(at(title.size().y, left), title, palette.text_primary);
    left += title_width + GAP;
    let line_room = (free - title_room - GAP).min(line_wants - GAP);
    if line_wants > 0.0 {
        is_cut |= line_room + 0.5 < line_wants - GAP;
        if line_room >= LEAST_LINE.min(line_wants - GAP) {
            let ink = palette.text_secondary;
            let line = text::line(ui, &line, TypeRole::Body.font(), ink, line_room + 0.5);
            let width = line.size().x;
            ui.painter().galley(at(line.size().y, left), line, ink);
            left += width + GAP;
        }
    }
    for chip in &heading.chips {
        paint_chip(ui, pos2(left, middle), (chip, TypeRole::Body.font()), &palette);
        left += chip_width(ui, chip) + GAP;
    }
    if has_small && let Some(pictures) = pictures {
        for NamedPicture { picture, .. } in &heading.pictures {
            let at = Rect::from_min_size(pos2(left, middle - SMALL / 2.0), Vec2::splat(SMALL));
            paint_picture(ui, pictures, (addon, picture), (at, tokens::RADIUS_TILE));
            left += SMALL + SMALL_GAP;
        }
    }
    is_cut
}

/// How wide a short word is in `font` with its dot.
pub(in crate::ui) fn chip_wide(ui: &Ui, chip: &Badge, font: FontId) -> f32 {
    let dot = if chip.tone == Tone::Neutral { 0.0 } else { DOT + DOT_GAP };
    dot + ui_widgets::elide::width(ui, &chip.text, font)
}

fn chip_width(ui: &Ui, chip: &Badge) -> f32 {
    chip_wide(ui, chip, TypeRole::Body.font())
}

/// The dot of a tone with its left end at `left`.
pub(in crate::ui) fn paint_dot(ui: &Ui, left: egui::Pos2, color: Color32) {
    ui.painter().circle_filled(left + vec2(DOT / 2.0, 0.0), DOT / 2.0, color);
}

/// A short word at `left` on its middle: a dot in its tone, then the word in the common ink, so a
/// colour never says something alone.
pub(in crate::ui) fn paint_chip(
    ui: &Ui,
    left: egui::Pos2,
    (chip, font): (&Badge, FontId),
    palette: &Palette,
) {
    let mut x = left.x;
    if let Some(color) = tone(chip.tone, palette) {
        paint_dot(ui, left, color);
        x += DOT + DOT_GAP;
    }
    let ink = palette.text_primary;
    let words = text::line(ui, &chip.text, font, ink, f32::INFINITY);
    ui.painter().galley(pos2(x, left.y - words.size().y / 2.0), words, ink);
}

//! The setup's last page: what a user can do with the first clip, each with a real picture of the
//! app, a line that says what it is, and an info mark that says how. The pictures ship with the
//! program and are decoded when the page shows; the setup's end forgets them ([`forget`]).

use bsp_i18n::{Text, text};
use bsp_store::library::picture;
use egui::accesskit::Role;
use egui::{
    Align, ColorImage, Context, Id, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions,
    Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use ui_theme::text::wrapped;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, motion};
use ui_widgets::controls::info;

/// One thing to do.
struct Tip {
    /// Its picture, a JPEG of [`WIDTH`] by 270 pixels.
    picture: &'static [u8],
    title: Text,
    words: Text,
    how: Text,
}

const TIPS: &[Tip] = &[
    Tip {
        picture: include_bytes!("../../../assets/setup/auto_clips.jpg"),
        title: text!("tips.auto_clips"),
        words: text!("tips.auto_clips_words"),
        how: text!("tips.auto_clips_how"),
    },
    Tip {
        picture: include_bytes!("../../../assets/setup/discord.jpg"),
        title: text!("tips.discord"),
        words: text!("tips.discord_words"),
        how: text!("tips.discord_how"),
    },
    Tip {
        picture: include_bytes!("../../../assets/setup/trim.jpg"),
        title: text!("tips.trim"),
        words: text!("tips.trim_words"),
        how: text!("tips.trim_how"),
    },
    Tip {
        picture: include_bytes!("../../../assets/setup/keys.jpg"),
        title: text!("tips.keys"),
        words: text!("tips.keys_words"),
        how: text!("tips.keys_how"),
    },
    Tip {
        picture: include_bytes!("../../../assets/setup/tags.jpg"),
        title: text!("tips.tags"),
        words: text!("tips.tags_words"),
        how: text!("tips.tags_how"),
    },
    Tip {
        picture: include_bytes!("../../../assets/setup/quick.jpg"),
        title: text!("tips.quick"),
        words: text!("tips.quick_words"),
        how: text!("tips.quick_how"),
    },
];

/// A picture's width in pixels, and its height as a share of it.
const WIDTH: u32 = 480;
const RATIO: f32 = 9.0 / 16.0;
/// The least width of a card before a line holds one fewer, and a card's corner. Ours.
const CARD_MIN: f32 = 260.0;
const CORNER: u8 = 10;
/// How much later each card rises than the one before it, in seconds.
const NEXT_AFTER: f64 = 0.05;
/// The info mark's room at the right of the words.
const MARK: f32 = 24.0;

fn kept(at: usize) -> Id {
    Id::unique("setup tip").with(at)
}

/// Lets the pictures go.
pub(super) fn forget(ctx: &Context) {
    for at in 0..TIPS.len() {
        ctx.data_mut(|data| data.remove::<TextureHandle>(kept(at)));
    }
}

/// The picture of the tip `at`; `None` where Windows cannot read it, and the card stays plain.
fn picture_of(ctx: &Context, at: usize, tip: &Tip) -> Option<TextureHandle> {
    let known = ctx.data(|data| data.get_temp::<TextureHandle>(kept(at)));
    known.or_else(|| {
        let read = picture::decode(tip.picture, WIDTH).ok()?;
        let size = [usize::try_from(read.width).ok()?, usize::try_from(read.height).ok()?];
        let image = ColorImage::from_rgba_unmultiplied(size, &read.pixels);
        let texture = ctx.load_texture("setup tip", image, TextureOptions::LINEAR);
        ctx.data_mut(|data| data.insert_temp(kept(at), texture.clone()));
        Some(texture)
    })
}

/// Draws the cards at `ui`'s cursor; `since` is when the page came up.
pub(super) fn show(ui: &mut Ui, since: f64) {
    let palette = theme::palette(ui.ctx());
    let width = ui.available_width();
    let gap = tokens::SPACE_L;
    #[expect(clippy::cast_precision_loss, reason = "at most three")]
    let wide = |count: usize| (width - gap * (count - 1) as f32) / count as f32;
    let per_line = (1..=3).rev().find(|n| wide(*n) >= CARD_MIN).unwrap_or(1);
    let card = wide(per_line);
    let pad = tokens::SPACE_M;
    let room = (card - 2.0 * pad - MARK, usize::MAX, Align::Min);
    let mut top = ui.cursor().min;
    let mut from = 0.0;
    for (line, tips) in TIPS.chunks(per_line).enumerate() {
        let words: Vec<_> = tips
            .iter()
            .map(|tip| {
                let title = (TypeRole::Label.font(), palette.text_primary);
                let under = (TypeRole::Small.font(), palette.text_secondary);
                (
                    wrapped(ui, tip.title.get(), title, room),
                    wrapped(ui, tip.words.get(), under, room),
                )
            })
            .collect();
        let tall = words.iter().map(|(title, under)| title.size().y + under.size().y);
        let tall = tall.fold(0.0, f32::max) + tokens::SPACE_XS + 2.0 * pad;
        let art = (card * RATIO).round();
        for (index, (tip, (title, under))) in tips.iter().zip(words).enumerate() {
            #[expect(clippy::cast_precision_loss, reason = "at most three")]
            let at = pos2(top.x + index as f32 * (card + gap), top.y);
            let place = Rect::from_min_size(at, vec2(card, art + tall));
            let t = super::part(ui, since, from, motion::SLOW.into());
            from += NEXT_AFTER;
            let mut child = ui.new_child(UiBuilder::new().id_salt((line, index)).max_rect(place));
            super::risen(&mut child, t, |ui| {
                let number = line * per_line + index;
                let picture = picture_of(ui.ctx(), number, tip);
                let said = ui.interact(place, ui.scope_id().with("tip"), Sense::hover());
                said.widget_info(|| {
                    let words = format!("{}. {}", tip.title.get(), tip.words.get());
                    WidgetInfo::labeled(Role::Label, true, words)
                });
                ui.painter().rect_filled(place, CORNER, palette.panel);
                if let Some(picture) = picture {
                    let round = egui::CornerRadius { nw: CORNER, ne: CORNER, sw: 0, se: 0 };
                    let shown = Rect::from_min_size(place.min, vec2(card, art));
                    egui::Image::new((picture.id(), shown.size()))
                        .corner_radius(round)
                        .paint_at(ui, shown);
                }
                let edge = Stroke::new(1.0, palette.line);
                ui.painter().rect_stroke(place, CORNER, edge, StrokeKind::Inside);
                let start = pos2(place.left() + pad, place.top() + art + pad);
                let next = start + vec2(0.0, title.size().y + tokens::SPACE_XS);
                ui.painter().galley(start, title, palette.text_primary);
                ui.painter().galley(next, under, palette.text_secondary);
                let corner = pos2(place.right() - pad - MARK + tokens::SPACE_XS, start.y);
                let mark = Rect::from_min_size(corner, vec2(MARK, MARK));
                let mut child = ui.new_child(UiBuilder::new().max_rect(mark));
                info::mark(&mut child, tip.title.get(), tip.how.get());
            });
        }
        top.y += art + tall + gap;
    }
    let used = Rect::from_min_max(ui.cursor().min, pos2(top.x + width, top.y - gap));
    ui.advance_cursor_after_rect(used);
}

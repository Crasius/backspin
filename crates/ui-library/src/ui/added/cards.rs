//! What add-ons say on a clip's card: marks in its picture's corner, and under the pointer a title
//! where the user gave none, a second line and a small picture before the words.
//!
//! An add-on is asked for the clips in view, in portions of [`PORTION`] clips of one game counted
//! from the oldest: a new clip changes only the last portion, and scrolling asks for the next one
//! instead of for every row. The answer of a portion stays while its game's clips are in the
//! library, so scrolling back shows it at once.

use std::collections::HashMap;
use std::iter;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip::ClipId as Id;
use backspin_contract::link::About;
use backspin_contract::place::{Badge, Card, Content, Place};
use backspin_contract::view::{Picture, Tone};
use bsp_i18n::inside;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::{Color32, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::{Added, Places};

use super::heading::tone;
use crate::logic::Model;
use crate::ui::card;

/// The clips asked for at once: about two screens of the usual wall.
const PORTION: usize = 64;
/// A mark in the corner: as the card's own (`crate::ui::card`).
pub const MARK: f32 = 22.0;
const MARK_PAD: f32 = tokens::SPACE_S;
const MARK_ICON_GAP: f32 = tokens::SPACE_XS;
const MARKS_GAP: f32 = tokens::SPACE_XS;
const MARK_GROUND: Color32 = Color32::from_black_alpha(150);
/// The ring of a mark that says how far something is.
const RING: f32 = 2.0;
const RING_STEPS: u8 = 40;

/// Who says something about the clips of a game: the add-on, its contribution, the game.
type Key = (String, String, String);

/// One portion's answer.
struct Answer {
    added: Rc<Added>,
    content: Arc<Content>,
    /// Each clip's card in it.
    of: HashMap<u128, usize>,
}

impl Answer {
    fn new(added: &Rc<Added>, content: Arc<Content>) -> Self {
        let cards = match &*content {
            Content::Cards(cards) => cards.as_slice(),
            _ => &[],
        };
        let of = cards.iter().enumerate().map(|(at, card)| (card.clip.0, at)).collect();
        Self { added: Rc::clone(added), content, of }
    }

    fn card(&self, clip: ClipId) -> Option<&Card> {
        let Content::Cards(cards) = &*self.content else { return None };
        cards.get(*self.of.get(&clip.as_u128())?)
    }
}

/// The cards the add-ons filled in.
#[derive(Default)]
pub(crate) struct Cards {
    /// Each game's clips, the oldest first, and each clip's place among them, at this version of
    /// the library.
    version: Option<u64>,
    games: HashMap<String, Vec<Id>>,
    places: HashMap<ClipId, usize>,
    answers: HashMap<Key, HashMap<usize, Answer>>,
}

/// What the add-ons say on one clip's card, the first one's words.
#[derive(Default)]
pub(crate) struct Face<'a> {
    pub badges: Vec<&'a Badge>,
    pub title: &'a str,
    pub line: &'a str,
    pub picture: Option<(&'a str, &'a Picture)>,
}

impl Face<'_> {
    /// Whether an add-on does something with the clip that has steps. A card shows one job: what
    /// the app itself says of the clip's place stands aside meanwhile.
    pub fn has_job(&self) -> bool {
        self.badges.iter().any(|badge| badge.step.is_some())
    }
}

impl Cards {
    fn read(&mut self, model: &Model) {
        if self.version == Some(model.version()) {
            return;
        }
        self.version = Some(model.version());
        self.games.clear();
        self.places.clear();
        for entry in model.shown().iter().rev() {
            let game = entry.sidecar.game.as_str();
            if !self.games.contains_key(game) {
                self.games.insert(game.to_owned(), Vec::new());
            }
            if let Some(clips) = self.games.get_mut(game) {
                self.places.insert(entry.id, clips.len());
                clips.push(Id(entry.id.as_u128()));
            }
        }
        let games = &self.games;
        self.answers.retain(|(_, _, game), portions| {
            let count = games.get(game).map_or(0, Vec::len);
            portions.retain(|portion, _| portion * PORTION < count);
            !portions.is_empty()
        });
    }

    /// Asks for the portions the clips `in_view` lie in (module doc).
    pub fn ask<'c>(
        &mut self,
        places: &Places,
        model: &Model,
        in_view: impl Iterator<Item = (ClipId, &'c str)>,
    ) {
        self.read(model);
        let mut wanted: Vec<(&str, usize)> = Vec::new();
        for (clip, game) in in_view {
            let Some(portion) = self.places.get(&clip).map(|at| at / PORTION) else { continue };
            if !wanted.contains(&(game, portion)) {
                wanted.push((game, portion));
            }
        }
        let mut by: HashMap<&str, Vec<Rc<Added>>> = HashMap::new();
        for (game, portion) in wanted {
            let all = by.entry(game).or_insert_with(|| places.at(&Place::Card, Some(game)));
            for added in all.iter() {
                let clips =
                    self.games.get(game).and_then(|clips| clips.chunks(PORTION).nth(portion));
                let about = About::Clips(clips.unwrap_or_default().to_vec());
                let Some(content) = places.show(added, about) else { continue };
                let key = (added.addon.clone(), added.contribution.id.clone(), game.to_owned());
                let portions = self.answers.entry(key).or_default();
                let is_known = portions
                    .get(&portion)
                    .is_some_and(|answer| Arc::ptr_eq(&answer.content, &content));
                if !is_known {
                    portions.insert(portion, Answer::new(added, content));
                }
            }
        }
        // An add-on that is off leaves nothing on a card.
        self.answers.retain(|(addon, contribution, game), _| {
            let own = places.at(&Place::Card, Some(game));
            own.iter().any(|own| own.addon == *addon && own.contribution.id == *contribution)
        });
    }

    /// What stands on the card of `entry`. Under a heading of the add-on `over` that add-on's line
    /// and picture are left out: the heading has said it.
    pub fn face(&self, entry: &ClipEntry, over: Option<&str>) -> Face<'_> {
        let (clip, game) = (entry.id, entry.sidecar.game.as_str());
        let mut face = Face::default();
        let Some(portion) = self.places.get(&clip).map(|at| at / PORTION) else { return face };
        let mut own: Vec<&Answer> = self
            .answers
            .iter()
            .filter(|((_, _, of), _)| of == game)
            .filter_map(|(_, portions)| portions.get(&portion))
            .collect();
        let order = |answer: &&Answer| {
            let own = &answer.added.contribution;
            (own.order, answer.added.addon.clone(), own.id.clone())
        };
        if own.len() > 1 {
            own.sort_by_key(order);
        }
        for answer in own {
            let Some(card) = answer.card(clip) else { continue };
            face.badges.extend(&card.badges);
            if face.title.is_empty() {
                face.title = &card.title;
            }
            let is_said = over == Some(answer.added.addon.as_str());
            if face.line.is_empty() && !is_said {
                face.line = &card.line;
            }
            if face.picture.is_none() && !is_said {
                face.picture =
                    card.picture.as_ref().map(|picture| (answer.added.addon.as_str(), picture));
            }
        }
        face
    }
}

/// Paints `badges` on the picture `frame` from `at` on, as far as they fit before `right`: an icon
/// alone as a disc, words in a pill. A job says its step in a pill that ends its words where the
/// picture ends, and how far it is along the picture's foot, as the app's own uploads do.
pub(in crate::ui) fn paint(
    ui: &Ui,
    (id, frame): (egui::Id, Rect),
    (at, right): (egui::Pos2, f32),
    badges: &[&Badge],
) {
    let mut left = at.x;
    let dark = theme::DARK;
    for (index, badge) in badges.iter().enumerate() {
        let icon =
            badge.icon.as_ref().map(|icon| icons::Icon::named(&icon.0).unwrap_or(icons::CIRCLE));
        let at = pos2(left, at.y);
        let rect = match (icon, badge.progress) {
            (Some(icon), Some(part)) if !badge.text.is_empty() => {
                let ink = tone(badge.tone, &dark).unwrap_or(dark.text_primary);
                let rect = card::pill(ui, (frame, at), (icon, &badge.text), (ink, 1.0));
                let [step, of] = badge.step.unwrap_or([1, 1]);
                card::bar(ui, frame, part, (step, of));
                rect
            }
            _ => match mark(ui, (at, right), icon, badge) {
                Some(rect) => rect,
                None => return,
            },
        };
        let hint = if badge.hint.is_empty() { &badge.text } else { &badge.hint };
        if !hint.is_empty() {
            ui.interact(rect, id.with(("added mark", index)), Sense::hover()).on_hover_text(hint);
        }
        left = rect.right() + MARKS_GAP;
    }
}

/// Paints one mark at `at`; none where it does not fit before `right`.
fn mark(
    ui: &Ui,
    (at, right): (egui::Pos2, f32),
    icon: Option<icons::Icon>,
    badge: &Badge,
) -> Option<Rect> {
    let dark = theme::DARK;
    let words = (!badge.text.is_empty()).then(|| {
        let font = TypeRole::Small.font();
        text::line(ui, &badge.text, font, dark.text_primary, f32::INFINITY)
    });
    let lead = if icon.is_some() { icons::SIZE_SMALL } else { 0.0 };
    let width = match &words {
        Some(words) => {
            let gap = if icon.is_some() { MARK_ICON_GAP } else { 0.0 };
            2.0 * MARK_PAD + lead + gap + words.size().x
        }
        None => MARK,
    };
    let rect = Rect::from_min_size(at, vec2(width, MARK));
    if rect.right() > right {
        return None;
    }
    let is_accent = words.is_none() && badge.progress.is_none() && badge.tone == Tone::Accent;
    let ink = if is_accent { None } else { tone(badge.tone, &dark) };
    let ink = ink.unwrap_or(dark.text_primary);
    let ground = if is_accent { dark.accent } else { MARK_GROUND };
    let Some(words) = words else {
        ui.painter().circle_filled(rect.center(), MARK / 2.0, ground);
        if let Some(icon) = icon {
            icons::paint(ui.painter(), icon, rect.center(), icons::SIZE_SMALL, ink);
        }
        if let Some(part) = badge.progress {
            ring(ui, rect.center(), part, dark.accent);
        }
        return Some(rect);
    };
    ui.painter().rect_filled(rect, tokens::RADIUS_PILL, ground);
    let mut x = rect.left() + MARK_PAD;
    if let Some(icon) = icon {
        let center = pos2(x + lead / 2.0, rect.center().y);
        icons::paint(ui.painter(), icon, center, icons::SIZE_SMALL, ink);
        x += lead + MARK_ICON_GAP;
    }
    let at = pos2(x, rect.center().y - words.size().y / 2.0);
    ui.painter().galley(at, words, dark.text_primary);
    Some(rect)
}

/// `part` of a circle inside a mark, from the top on.
fn ring(ui: &Ui, center: egui::Pos2, part: f32, color: Color32) {
    let radius = (MARK - RING) / 2.0;
    let turn = part.clamp(0.0, 1.0) * std::f32::consts::TAU;
    let points = (0..=RING_STEPS)
        .map(|step| {
            let angle =
                turn * f32::from(step) / f32::from(RING_STEPS) - std::f32::consts::FRAC_PI_2;
            center + Vec2::angled(angle) * radius
        })
        .collect();
    ui.painter().add(Shape::line(points, Stroke::new(RING, color)));
}

/// What the marks say, for a screen reader.
pub(in crate::ui) fn spoken(face: &Face<'_>) -> String {
    // A mark's own words stand inside a sentence here.
    let words = face
        .badges
        .iter()
        .map(|badge| inside(if badge.hint.is_empty() { &badge.text } else { &badge.hint }));
    let mut said = String::new();
    for part in iter::once(face.line.to_owned()).chain(words).filter(|part| !part.is_empty()) {
        said.push_str(", ");
        said.push_str(&part);
    }
    said
}

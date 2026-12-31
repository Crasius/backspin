//! An export queue in three columns, with cards to pick several of and to move.
//! Shows `drags`, `takes_order`, `takes_items`, `progress` and clicks with Ctrl and Shift.

use backspin::prelude::*;

use crate::lists::{Selection, insert_beside, is_carried};
use crate::page_intro;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportColumn {
    Queued,
    Exporting,
    Done,
}

impl ExportColumn {
    const ALL: [Self; 3] = [Self::Queued, Self::Exporting, Self::Done];

    const fn title(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Exporting => "Exporting",
            Self::Done => "Done",
        }
    }

    /// The column to its left; the first one has none and stays.
    const fn previous(self) -> Self {
        match self {
            Self::Queued | Self::Exporting => Self::Queued,
            Self::Done => Self::Exporting,
        }
    }

    /// The column to its right; the last one has none and stays.
    const fn next(self) -> Self {
        match self {
            Self::Queued => Self::Exporting,
            Self::Exporting | Self::Done => Self::Done,
        }
    }
}

#[derive(Clone, Debug)]
enum ExportState {
    /// Why it has not started yet.
    Waiting(&'static str),
    /// The share that is done, from 0 to 1.
    Running(f32),
    /// Why it stopped.
    Failed(&'static str),
    /// What came out of it.
    Finished(&'static str),
}

#[derive(Clone, Debug)]
pub struct ExportCard {
    id: String,
    title: String,
    preset: &'static str,
    is_master: bool,
    column: ExportColumn,
    state: ExportState,
}

fn first_cards() -> Vec<ExportCard> {
    vec![
        ExportCard {
            id: "exp-1".into(),
            title: "Overtime Clutch 1v4".into(),
            preset: "4K Master",
            is_master: true,
            column: ExportColumn::Queued,
            state: ExportState::Waiting("Waiting: game is running"),
        },
        ExportCard {
            id: "exp-2".into(),
            title: "Mid Window Double".into(),
            preset: "1080p Portable",
            is_master: false,
            column: ExportColumn::Queued,
            state: ExportState::Waiting("Waiting: queued behind Overtime Clutch"),
        },
        ExportCard {
            id: "exp-3".into(),
            title: "Desert Mirage Ace".into(),
            preset: "4K Master",
            is_master: true,
            column: ExportColumn::Exporting,
            state: ExportState::Running(0.64),
        },
        ExportCard {
            id: "exp-4".into(),
            title: "Final Round Smoke Defuse".into(),
            preset: "1080p 60 fps",
            is_master: false,
            column: ExportColumn::Exporting,
            state: ExportState::Failed("Hardware encoder session busy"),
        },
        ExportCard {
            id: "exp-5".into(),
            title: "Warmup Flick Reel".into(),
            preset: "720p Phone",
            is_master: false,
            column: ExportColumn::Done,
            state: ExportState::Finished("Ready · 38 MB"),
        },
    ]
}

/// Three columns with the exports that wait, run and are done.
#[component]
pub struct ExportBoard {
    #[default(first_cards())]
    cards: State<Vec<ExportCard>>,
    selection: State<Selection>,
    is_paused: State<bool>,
}

impl Component for ExportBoard {
    fn view(&self) -> View {
        let columns = ExportColumn::ALL.map(|export_column| self.column_with_cards(export_column));
        let columns = column(columns)
            .gap(Space::Medium)
            .when(wide(760.0), |look| look.across().align(Align::Start));
        scroll(column((self.header(), columns)).gap(Space::Large).pad(Space::Large))
    }
}

impl ExportBoard {
    fn header(&self) -> View {
        let intro = page_intro(
            "Export Board",
            "Drag cards to reorder or move between columns. Ctrl/Shift picks several; Alt+arrows moves by keyboard.",
        );
        let picked_count = self.selection.get().ids.len();
        let picked_chip =
            (picked_count > 0).then(|| chip(format!("{picked_count} picked")).tone(Tone::Accent));
        let is_paused = self.is_paused.get();
        let pause_button = button(if is_paused { "Resume all" } else { "Pause all" })
            .icon(if is_paused { Icon::PLAY } else { Icon::PAUSE })
            .room_for(["Pause all", "Resume all"])
            .on_click(Self::pause_or_resume_exports);
        let controls = row((picked_chip, pause_button)).gap(Space::Small).align(Align::Center);
        row((intro.grow(), controls)).gap(Space::Medium).when(narrow(560.0), Roomed::down)
    }

    fn column_with_cards(&self, export_column: ExportColumn) -> View {
        let mut cards = self.cards.get();
        cards.retain(|card| card.column == export_column);
        let selection = self.selection.get();

        let card_count = chip(cards.len().to_string()).number();
        let header = row((heading(export_column.title()).grow(), card_count)).align(Align::Center);
        let body = if cards.is_empty() {
            vec![small("Drop cards here").muted().pad(Space::Medium)]
        } else {
            each(&cards, |card| card.id.clone(), |card| self.export_card(card, &selection))
        };
        column((header, column(body).gap(Space::Small).min_height(180.0)))
            .gap(Space::Small)
            .pad(Space::Medium)
            .corners(Corners::Card)
            .fill(Color::GROUND)
            .edge(1.0, Color::Line)
            .takes_items(
                format!("Move to {}", export_column.title()),
                Self::move_cards_to_column.with(export_column),
            )
            .when(DropOver, |look| {
                look.fill(Color::Tone(Tone::Accent).faded(0.10)).edge(2.0, Tone::Accent)
            })
            .grow()
    }

    /// A card with all that a hand and the keyboard can do to it.
    fn export_card(&self, card: &ExportCard, selection: &Selection) -> View {
        let id = &card.id;
        let view = card_face(card, self.is_paused.get())
            .selected(selection.contains(id))
            .named(&card.title)
            .drags(id)
            .drags_with(&selection.ids)
            .takes_order("Move here", Self::move_cards_beside.with(id.clone()))
            .on(Click.alone(), Self::pick_card.with(id.clone()))
            .on(Click.ctrl(), Self::toggle_card.with(id.clone()))
            .on(Click.shift(), Self::pick_cards_up_to.with(id.clone()))
            .on(Key::UP.alt(), Self::move_card_up.with(id.clone()))
            .on(Key::DOWN.alt(), Self::move_card_down.with(id.clone()))
            .on(Key::RIGHT.alt(), Self::move_cards_right.with(id.clone()))
            .on(Key::LEFT.alt(), Self::move_cards_left.with(id.clone()));
        if card.is_master { view.drags_as(master_pill(&card.title)) } else { view }
    }

    fn pause_or_resume_exports(&self) {
        self.is_paused.update(|is_paused| *is_paused = !*is_paused);
    }

    fn retry_export(&self, id: String) {
        self.cards.update(|cards| {
            if let Some(card) = cards.iter_mut().find(|card| card.id == id) {
                card.column = ExportColumn::Exporting;
                card.state = ExportState::Running(0.15);
            }
        });
    }

    fn dismiss_card(&self, id: String) {
        self.cards.update(|cards| cards.retain(|card| card.id != id));
        self.selection.update(|selection| selection.remove(&id));
    }

    fn pick_card(&self, id: String) {
        self.selection.set(Selection::only(&id));
    }

    fn toggle_card(&self, id: String) {
        self.selection.update(|selection| selection.toggle(&id));
    }

    fn pick_cards_up_to(&self, id: String) {
        let ids: Vec<String> = self.cards.get().into_iter().map(|card| card.id).collect();
        self.selection.update(|selection| selection.extend_to(&id, &ids));
    }

    fn move_cards_to_column(&self, export_column: ExportColumn, carried: Carried) {
        self.cards.update(|cards| {
            let moved_cards = take_carried(cards, &carried, export_column);
            cards.extend(moved_cards);
        });
    }

    fn move_cards_beside(&self, target_id: String, carried: Carried) {
        if is_carried(&carried, &target_id) {
            return;
        }
        self.cards.update(|cards| {
            let target = cards.iter().find(|card| card.id == target_id);
            let Some(target_column) = target.map(|card| card.column) else { return };
            let moved_cards = take_carried(cards, &carried, target_column);
            insert_beside(cards, moved_cards, carried.spot, |card| card.id == target_id);
        });
    }

    fn move_card_up(&self, id: String) {
        self.cards.update(|cards| {
            let Some(position) = cards.iter().position(|card| card.id == id) else { return };
            let is_neighbour = |card: &ExportCard| card.column == cards[position].column;
            if let Some(above) = cards[..position].iter().rposition(is_neighbour) {
                cards.swap(position, above);
            }
        });
    }

    fn move_card_down(&self, id: String) {
        self.cards.update(|cards| {
            let Some(position) = cards.iter().position(|card| card.id == id) else { return };
            let is_neighbour = |card: &ExportCard| card.column == cards[position].column;
            let first_below = position + 1;
            if let Some(cards_between) = cards[first_below..].iter().position(is_neighbour) {
                cards.swap(position, first_below + cards_between);
            }
        });
    }

    fn move_cards_left(&self, id: String) {
        self.change_columns(id, ExportColumn::previous);
    }

    fn move_cards_right(&self, id: String) {
        self.change_columns(id, ExportColumn::next);
    }

    /// Moves the card, and with it all that are picked when it is one of them.
    fn change_columns(&self, id: String, changed: fn(ExportColumn) -> ExportColumn) {
        let selection = self.selection.get();
        let moving_ids = if selection.contains(&id) { selection.ids } else { vec![id] };
        self.cards.update(|cards| {
            for card in cards.iter_mut().filter(|card| moving_ids.contains(&card.id)) {
                card.column = changed(card.column);
            }
        });
    }
}

/// What a card shows, and how it looks while it is picked or dragged.
fn card_face(card: &ExportCard, is_paused: bool) -> View {
    let preset_tone = if card.is_master { Tone::Accent } else { Tone::Neutral };
    let header = row((label(&card.title).one_line().grow(), chip(card.preset).tone(preset_tone)))
        .gap(Space::Small)
        .align(Align::Center);
    let has_failed = matches!(card.state, ExportState::Failed(_));
    column((header, state_line(card, is_paused)))
        .gap(Space::Small)
        .pad(Space::Medium)
        .corners(Corners::Card)
        .fill(Color::Surface)
        .edge(1.0, Color::Line)
        .when(has_failed, |look| look.edge(1.0, Tone::Bad))
        .when(Selected, |look| {
            let tint = Color::Tone(Tone::Accent).faded(0.10);
            look.edge(2.0, Tone::Accent).fill([Color::Surface, tint])
        })
        .when(Hover & !Selected, |look| look.fill([Color::Surface, Color::HOVER]))
        .when(Dragged, |look| look.opacity(0.45))
        .eases(120)
}

/// What stands under a card's name: what it waits for, how far it is, or how it ended.
fn state_line(card: &ExportCard, is_paused: bool) -> View {
    match card.state {
        ExportState::Waiting(reason) => waiting_line(reason),
        ExportState::Running(share_done) => running_line(share_done, is_paused),
        ExportState::Failed(reason) => failed_line(&card.id, reason),
        ExportState::Finished(summary) => finished_line(&card.id, summary),
    }
}

fn waiting_line(reason: &str) -> View {
    row((icon(Icon::CLOCK).size(13.0).ink(Color::Muted), small(reason).muted()))
        .gap(6.0)
        .align(Align::Center)
}

fn running_line(share_done: f32, is_paused: bool) -> View {
    let percent = (share_done * 100.0).round();
    let doing = if is_paused { "Paused at" } else { "Encoding" };
    let caption = small(format!("{doing} {percent}%")).muted();
    let number = small(format!("{percent}%")).number();
    column((row((caption.grow(), number)).align(Align::Center), progress(share_done))).gap(4.0)
}

fn failed_line(id: &str, reason: &str) -> View {
    let what_happened =
        row((icon(Icon::WARNING_CIRCLE).size(14.0).ink(Tone::Bad), small(reason).tone(Tone::Bad)))
            .gap(6.0)
            .align(Align::Center);
    let retry = button("Try again")
        .quiet()
        .icon(Icon::ARROW_CLOCKWISE)
        .on_click(ExportBoard::retry_export.with(id.to_owned()));
    column((what_happened, row((spacer(), retry)))).gap(6.0)
}

fn finished_line(id: &str, summary: &str) -> View {
    let dismiss = button("Dismiss").quiet().on_click(ExportBoard::dismiss_card.with(id.to_owned()));
    row((
        icon(Icon::CHECK_CIRCLE).size(14.0).ink(Tone::Good),
        small(summary).tone(Tone::Good).grow(),
        dismiss,
    ))
    .gap(6.0)
    .align(Align::Center)
}

/// What a master looks like in the hand: a small pill in place of the whole card.
fn master_pill(title: &str) -> View {
    row((
        icon(Icon::FILM_STRIP).size(14.0).ink(Tone::Accent),
        label(title),
        chip("4K").tone(Tone::Accent),
    ))
    .gap(6.0)
    .pad(Pads::of(10.0, 6.0))
    .corners(Corners::Round)
    .fill(Color::Surface)
    .edge(1.5, Tone::Accent)
    .floating()
}

/// Takes the carried cards out of the list, each already in its new column.
fn take_carried(
    cards: &mut Vec<ExportCard>,
    carried: &Carried,
    new_column: ExportColumn,
) -> Vec<ExportCard> {
    cards
        .extract_if(.., |card| is_carried(carried, &card.id))
        .map(|card| ExportCard { column: new_column, ..card })
        .collect()
}

#[cfg(test)]
mod tests {
    use backspin::contract::view::Spot;
    use backspin::prelude::{Click, Key};
    use backspin::test::TestApp;

    use crate::Workbench;

    #[test]
    fn board_reorder_multiselect_cross_column_alt_arrows_retry_dismiss_pause() {
        let mut app = TestApp::<Workbench>::new();
        let mut page = app.page("board");
        assert!(page.sees("Waiting: game is running"));
        assert!(page.sees("Hardware encoder session busy"));
        assert!(page.sees("Ready · 38 MB"));
        page.shot("board");
        page.sized(380.0, 760.0).shot("board-narrow");

        page.sized(1100.0, 760.0);
        // Multi-select two cards in Queued and drag them together into Exporting.
        page.by_hand("Overtime Clutch 1v4", Click.alone());
        page.by_hand("Mid Window Double", Click.ctrl());
        assert!(page.sees("2 picked"));
        page.shot("board-picked");
        page.drags_over("Overtime Clutch 1v4", Spot::Before, "Desert Mirage Ace")
            .shot("board-held");

        assert!(page.drag("Overtime Clutch 1v4", Spot::Before, "Desert Mirage Ace").is_ok());

        // Move a card across columns with Alt+Right.
        page.by_hand("Desert Mirage Ace", Key::RIGHT.alt());

        // Retry failed card, dismiss finished card, pause all.
        page.click("Try again");
        assert!(!page.sees("Hardware encoder session busy"));

        page.click("Dismiss");
        assert!(!page.sees("Warmup Flick Reel"));

        page.click("Pause all");
        assert!(page.sees("Resume all"));
        page.shot("board-paused");
    }
}

//! An export queue in three columns, with cards to pick several of and to move.
//! Shows `drags`, `takes_order`, `takes_items`, `progress` and clicks with Ctrl and Shift.

use backspin::prelude::*;

use crate::Workbench;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportCol {
    Queued,
    Exporting,
    Done,
}

impl ExportCol {
    pub const ALL: [Self; 3] = [Self::Queued, Self::Exporting, Self::Done];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Exporting => "Exporting",
            Self::Done => "Done",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExportState {
    Waiting(&'static str),
    Running(f32),
    Failed(&'static str),
    Finished(&'static str),
}

#[derive(Clone, Debug)]
pub struct ExportCard {
    pub id: String,
    pub title: String,
    pub preset: &'static str,
    pub is_master: bool,
    pub col: ExportCol,
    pub state: ExportState,
}

pub fn initial_board() -> Vec<ExportCard> {
    vec![
        ExportCard {
            id: "exp-1".into(),
            title: "Overtime Clutch 1v4".into(),
            preset: "4K Master",
            is_master: true,
            col: ExportCol::Queued,
            state: ExportState::Waiting("Waiting: game is running"),
        },
        ExportCard {
            id: "exp-2".into(),
            title: "Mid Window Double".into(),
            preset: "1080p Portable",
            is_master: false,
            col: ExportCol::Queued,
            state: ExportState::Waiting("Waiting: queued behind Overtime Clutch"),
        },
        ExportCard {
            id: "exp-3".into(),
            title: "Desert Mirage Ace".into(),
            preset: "4K Master",
            is_master: true,
            col: ExportCol::Exporting,
            state: ExportState::Running(0.64),
        },
        ExportCard {
            id: "exp-4".into(),
            title: "Final Round Smoke Defuse".into(),
            preset: "1080p 60 fps",
            is_master: false,
            col: ExportCol::Exporting,
            state: ExportState::Failed("Hardware encoder session busy"),
        },
        ExportCard {
            id: "exp-5".into(),
            title: "Warmup Flick Reel".into(),
            preset: "720p Phone",
            is_master: false,
            col: ExportCol::Done,
            state: ExportState::Finished("Ready · 38 MB"),
        },
    ]
}

fn waiting(reason: &str) -> View {
    let line = row((icon(Icon::CLOCK).size(13.0).ink(Color::Muted), small(reason).muted()));
    column((line.gap(6.0).align(Align::Center),))
}

fn running(part: f32, paused: bool) -> View {
    let percent = (part * 100.0).round();
    let caption =
        if paused { format!("Paused at {percent}%") } else { format!("Encoding {percent}%") };
    column((
        row((small(caption).muted().grow(), small(format!("{percent}%")).number()))
            .align(Align::Center),
        progress(Some(part)),
    ))
    .gap(4.0)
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

impl Workbench {
    pub fn board_page(&self) -> View {
        let cards = self.board_cards.get();
        let picked = self.board_picked.get();
        let paused = self.board_paused.get();

        let cols: Vec<View> = ExportCol::ALL
            .into_iter()
            .map(|col| {
                let in_col: Vec<&ExportCard> = cards.iter().filter(|c| c.col == col).collect();
                let count = in_col.len();
                let rendered =
                    each(in_col, |c| c.id.clone(), |c| self.board_card(c, &picked, paused));
                let body = if rendered.is_empty() {
                    vec![small("Drop cards here").muted().pad(Space::Medium)]
                } else {
                    rendered
                };
                column((
                    row((heading(col.title()).grow(), chip(count.to_string()).number()))
                        .align(Align::Center),
                    column(body).gap(Space::Small).min_height(180.0),
                ))
                .gap(Space::Small)
                .pad(Space::Medium)
                .corners(Corners::Card)
                .fill(Color::GROUND)
                .edge(1.0, Color::Line)
                .takes_items(format!("Move to {}", col.title()), Self::board_drop_col.with(col))
                .when(DropOver, |own| {
                    own.fill(Color::Tone(Tone::Accent).faded(0.10)).edge(2.0, Tone::Accent)
                })
                .grow()
            })
            .collect();

        let pause_label = if paused { "Resume all" } else { "Pause all" };
        let header = row((
            column((
                title("Export Board"),
                small("Drag cards to reorder or move between columns. Ctrl/Shift picks several; Alt+arrows moves by keyboard.")
                    .muted(),
            ))
            .gap(2.0)
            .grow(),
            row((
                (!picked.is_empty()).then(|| chip(format!("{} picked", picked.len())).tone(Tone::Accent)),
                button(pause_label)
                    .icon(if paused { Icon::PLAY } else { Icon::PAUSE })
                    .room_for(["Pause all", "Resume all"])
                    .on_click(Self::board_toggle_pause),
            ))
            .gap(Space::Small)
            .align(Align::Center),
        ))
        .gap(Space::Medium)
        .when(narrow(560.0), Roomed::down);

        let columns_view = column(cols)
            .gap(Space::Medium)
            .when(wide(760.0), |own| own.across().align(Align::Start));

        scroll(column((header, columns_view)).gap(Space::Large).pad(Space::Large))
    }

    fn board_card(&self, own: &ExportCard, picked: &[String], paused: bool) -> View {
        let is_picked = picked.contains(&own.id);
        let id = own.id.clone();

        let detail = Self::board_detail(own, paused);

        let is_failed = matches!(own.state, ExportState::Failed(_));
        let mut face = column((
            row((
                label(&own.title).one_line().grow(),
                chip(own.preset).tone(if own.is_master { Tone::Accent } else { Tone::Neutral }),
            ))
            .gap(Space::Small)
            .align(Align::Center),
            detail,
        ))
        .gap(Space::Small)
        .pad(Space::Medium)
        .corners(Corners::Card)
        .fill(Color::Surface)
        .edge(1.0, Color::Line)
        .when(is_failed, |s| s.edge(1.0, Tone::Bad))
        .when(Selected, |s| {
            s.edge(2.0, Tone::Accent).fill([Color::Surface, Color::Tone(Tone::Accent).faded(0.10)])
        })
        .when(Hover & !Selected, |s| s.fill([Color::Surface, Color::HOVER]))
        .when(Dragged, |s| s.opacity(0.45))
        .eases(120)
        .selected(is_picked)
        .named(&own.title)
        .drags(id.clone())
        .drags_with(picked.to_vec())
        .takes_order("Move here", Self::board_drop_beside.with(id.clone()))
        .on(Click.alone(), Self::board_pick.with(id.clone()))
        .on(Click.ctrl(), Self::board_ctrl_pick.with(id.clone()))
        .on(Click.shift(), Self::board_shift_pick.with(id.clone()))
        .on(Key::UP.alt(), Self::board_nudge.with((id.clone(), -1)))
        .on(Key::DOWN.alt(), Self::board_nudge.with((id.clone(), 1)))
        .on(Key::RIGHT.alt(), Self::board_shift_col.with((id.clone(), 1)))
        .on(Key::LEFT.alt(), Self::board_shift_col.with((id.clone(), -1)));

        if own.is_master {
            face = face.drags_as(master_pill(&own.title));
        }

        face
    }

    /// What stands under a card's name: what it waits for, how far it is, or how it ended.
    fn board_detail(own: &ExportCard, paused: bool) -> View {
        match &own.state {
            ExportState::Waiting(reason) => waiting(reason),
            ExportState::Running(part) => running(*part, paused),
            ExportState::Failed(reason) => Self::board_failed(&own.id, reason),
            ExportState::Finished(summary) => Self::board_finished(&own.id, summary),
        }
    }

    fn board_failed(id: &str, reason: &str) -> View {
        column((
            row((
                icon(Icon::WARNING_CIRCLE).size(14.0).ink(Tone::Bad),
                small(reason).tone(Tone::Bad),
            ))
            .gap(6.0)
            .align(Align::Center),
            row((
                spacer(),
                button("Try again")
                    .quiet()
                    .icon(Icon::ARROW_CLOCKWISE)
                    .on_click(Self::board_retry.with(id.to_owned())),
            )),
        ))
        .gap(6.0)
    }

    fn board_finished(id: &str, summary: &str) -> View {
        row((
            icon(Icon::CHECK_CIRCLE).size(14.0).ink(Tone::Good),
            small(summary).tone(Tone::Good).grow(),
            button("Dismiss").quiet().on_click(Self::board_dismiss.with(id.to_owned())),
        ))
        .gap(6.0)
        .align(Align::Center)
    }

    fn board_toggle_pause(&self) {
        self.board_paused.update(|p| *p = !*p);
    }

    fn board_retry(&self, id: String) {
        self.board_cards.update(|all| {
            if let Some(card) = all.iter_mut().find(|c| c.id == id) {
                card.col = ExportCol::Exporting;
                card.state = ExportState::Running(0.15);
            }
        });
    }

    fn board_dismiss(&self, id: String) {
        self.board_cards.update(|all| all.retain(|c| c.id != id));
        self.board_picked.update(|p| p.retain(|x| x != &id));
    }

    fn board_pick(&self, id: String) {
        self.board_picked.set(vec![id.clone()]);
        self.board_anchor.set(Some(id));
    }

    fn board_ctrl_pick(&self, id: String) {
        self.board_picked.update(|p| {
            if let Some(i) = p.iter().position(|x| x == &id) {
                p.remove(i);
            } else {
                p.push(id.clone());
            }
        });
        self.board_anchor.set(Some(id));
    }

    fn board_shift_pick(&self, id: String) {
        let all = self.board_cards.get();
        let anchor = self.board_anchor.get().unwrap_or_else(|| id.clone());
        let a = all.iter().position(|c| c.id == anchor).unwrap_or(0);
        let b = all.iter().position(|c| c.id == id).unwrap_or(a);
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        self.board_picked.set(all[lo..=hi].iter().map(|c| c.id.clone()).collect());
    }

    fn board_drop_col(&self, col: ExportCol, carried: Carried) {
        let moving: Vec<String> = carried.all().map(str::to_owned).collect();
        self.board_cards.update(|all| {
            let mut pulled = Vec::new();
            all.retain(|c| {
                if moving.contains(&c.id) {
                    let mut moved = c.clone();
                    moved.col = col;
                    pulled.push(moved);
                    false
                } else {
                    true
                }
            });
            all.extend(pulled);
        });
    }

    fn board_drop_beside(&self, target_id: String, carried: Carried) {
        let moving: Vec<String> = carried.all().map(str::to_owned).collect();
        if moving.contains(&target_id) {
            return;
        }
        self.board_cards.update(|all| {
            let Some(target_col) = all.iter().find(|c| c.id == target_id).map(|c| c.col) else {
                return;
            };
            let mut pulled = Vec::new();
            all.retain(|c| {
                if moving.contains(&c.id) {
                    let mut moved = c.clone();
                    moved.col = target_col;
                    pulled.push(moved);
                    false
                } else {
                    true
                }
            });
            if let Some(pos) = all.iter().position(|c| c.id == target_id) {
                let at = if carried.spot == Spot::After { pos + 1 } else { pos };
                for (i, card) in pulled.into_iter().enumerate() {
                    all.insert(at + i, card);
                }
            } else {
                all.extend(pulled);
            }
        });
    }

    fn board_nudge(&self, (id, dir): (String, isize)) {
        self.board_cards.update(|all| {
            let Some(pos) = all.iter().position(|c| c.id == id) else { return };
            let col = all[pos].col;
            let in_col: Vec<usize> =
                all.iter().enumerate().filter(|(_, c)| c.col == col).map(|(i, _)| i).collect();
            let Some(at) = in_col.iter().position(|&i| i == pos) else { return };
            let next = if dir < 0 { at.saturating_sub(1) } else { (at + 1).min(in_col.len() - 1) };
            all.swap(in_col[at], in_col[next]);
        });
    }

    fn board_shift_col(&self, (id, dir): (String, isize)) {
        let moving = {
            let picked = self.board_picked.get();
            if picked.contains(&id) { picked } else { vec![id] }
        };
        self.board_cards.update(|all| {
            for c in all.iter_mut() {
                if moving.contains(&c.id) {
                    let at = ExportCol::ALL.iter().position(|&x| x == c.col).unwrap_or(0);
                    c.col = ExportCol::ALL[at.saturating_add_signed(dir).min(2)];
                }
            }
        });
    }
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

//! The widgets' own words in German: they follow a switch while the widgets stand, and the longer
//! ones are not cut, do not overlap and stay in their card. One test: the language is the whole
//! process's, so it has a binary of its own.

#[cfg(test)]
mod tests {
    use bsp_i18n::{LANGUAGES, set_language};
    use bsp_model::time::WallTime;
    use egui::accesskit::Role;
    use egui::{Id, Rect, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use ui_theme::test_support::{self, clip_check};
    use ui_theme::toasts::{ToastAction, Toasts, WaysOut};
    use ui_widgets::controls::{buttons, chips, keys};
    use ui_widgets::feedback::job_card::{
        self, Act, Batch, CARD_WIDTH, Failed, Failure, JobCard, QueueRow, RowState, Running,
        Waiting,
    };
    use ui_widgets::feedback::{refresh_status, toast};
    use ui_widgets::time_text;

    const CLIP: &str = "Clutch 1v3, 3 kills";
    const WINDOW: egui::Vec2 = vec2(700.0, 600.0);
    /// The cards' free rect: the lower right of the window.
    const FREE: Rect = Rect { min: pos2(300.0, 200.0), max: pos2(700.0, 600.0) };

    /// A failure with the ways `bsp-app` gives one.
    const fn failure(ways: &'static [Act]) -> Failure<'static> {
        Failure { clip: CLIP, sentence: "Das Laufwerk ist voll.", ways }
    }

    /// The cards whose words are the widget's own, with each set of buttons a foot can hold.
    fn cards() -> Vec<JobCard<'static>> {
        const QUEUE: [QueueRow<'static>; 3] = [
            QueueRow { clip: CLIP, state: RowState::Done("18.9 MB") },
            QueueRow { clip: CLIP, state: RowState::Waiting },
            QueueRow { clip: CLIP, state: RowState::Failed },
        ];
        const TRIM: [Failure<'static>; 1] = [failure(&[Act::OpenInTrim, Act::EditPreset])];
        const DISK: [Failure<'static>; 1] = [failure(&[Act::TryAgain, Act::OpenFolder])];
        const FOLDER: [Failure<'static>; 2] =
            [failure(&[Act::ChangeFolder]), failure(&[Act::TryAgain])];
        const PRESET: [Failure<'static>; 2] =
            [failure(&[Act::EditPreset]), failure(&[Act::ChangeFolder])];
        const AGAIN: [Failure<'static>; 2] =
            [failure(&[Act::TryAgain]), failure(&[Act::EditPreset])];
        let running = Running {
            at: 12,
            of: 25,
            clip: CLIP,
            preset: "Discord",
            step: "Encoding 720p60 at 3.1 Mbit/s",
            fraction: 0.63,
            left: Some("0:18"),
            queue: &QUEUE,
            is_open: true,
        };
        let batch = |failures| {
            let (count, preset) = (5, "Discord");
            JobCard::Batch(Batch { count, preset, total: "93 MB", took: "3:52", failures })
        };
        let waiting =
            Waiting { clip: CLIP, preset: "Discord", game: "Counter-Strike 2", fraction: 0.4 };
        let failed = Failed { sentence: "Voll.", ways: &[Act::TryAgain, Act::OpenFolder] };
        vec![
            JobCard::Running(running),
            JobCard::Waiting(waiting),
            JobCard::Failed(failed),
            batch(&[]),
            batch(&TRIM),
            batch(&DISK),
            batch(&FOLDER),
            batch(&PRESET),
            batch(&AGAIN),
        ]
    }

    struct Page {
        card: JobCard<'static>,
        card_rect: Rect,
        toasts: Toasts,
    }

    fn draw(ui: &mut egui::Ui, page: &mut Page) {
        ui.set_width(280.0);
        buttons::favourite(false).show(ui);
        keys::key_capture(ui, None, "Hotkey");
        chips::tag_chip(ui, "ace", chips::TagGround::Field);
        chips::copy_chip(ui, "D:\\Clips", "D:\\Clips", 200.0);
        chips::key_hint(ui, "Ctrl+Space");
        refresh_status::refresh_status(ui, refresh_status::Refresh::Failed("Offline"), 260.0);
        page.card_rect = job_card::show(ui.ctx(), &page.card, FREE).rect;
        let above = Rect::from_min_max(pos2(0.0, 0.0), pos2(FREE.right(), page.card_rect.top()));
        toast::show(ui, &mut page.toasts, above, &mut toast::Alone);
    }

    #[test]
    fn the_widgets_words_follow_a_switch_and_hold_in_german() {
        let mut toasts = Toasts::default();
        let ways = WaysOut::new(ToastAction::retry(Id::unique("retry")));
        toasts.error(0.0, "Nicht gespeichert.", ways);
        let page = Page { card: cards()[0], card_rect: Rect::NOTHING, toasts };
        let mut harness = Harness::builder()
            .with_size(WINDOW)
            .with_context_setup(|ctx| {
                test_support::install(ctx);
                ui_widgets::install(ctx);
            })
            .build_ui_state(draw, page);
        harness.run();
        let moment = WallTime::from_unix_millis(1_794_000_600_000);
        let english = ["Favourite", "Remove tag ace", "Exporting 12 of 25", "Dismiss"];
        let german = ["Favorit", "Tag ace entfernen", "Export 12 von 25 läuft"];
        for words in english {
            assert!(harness.query_by_label(words).is_some(), "{words}");
        }
        let hotkey = |harness: &Harness<'_, Page>| {
            harness.get_by_label("Hotkey").value().unwrap_or_default()
        };
        assert_eq!(hotkey(&harness), "Not set");
        assert_eq!(harness.query_all_by_label("Retry").count(), 2, "the toast's and the slot's");
        assert_eq!(time_text::date(moment, 0), "2026-11-06 21:30");

        set_language(&LANGUAGES[1]);
        harness.run();
        for words in german {
            assert!(harness.query_by_label(words).is_some(), "{words}");
        }
        for words in english {
            assert!(harness.query_by_label(words).is_none(), "{words} stands still");
        }
        assert_eq!(hotkey(&harness), "Nicht belegt");
        assert_eq!(harness.query_all_by_label("Erneut versuchen").count(), 2);
        assert_eq!(time_text::date(moment, 0), "06.11.2026 21:30");
        let mut findings = Vec::new();
        for card in cards() {
            harness.state_mut().card = card;
            harness.run();
            let title = job_card::lines(&card).title.into_owned();
            let found = clip_check::inspect_with_elisions(&mut harness);
            findings.extend(found.into_iter().map(|finding| format!("{title}: {finding}")));
            let rect = harness.state().card_rect;
            assert!((rect.width() - CARD_WIDTH).abs() < 0.5, "{title}: {rect:?}");
            for way in job_card::lines(&card).ways {
                let name = way.label();
                for button in harness.query_all_by_role_and_label(Role::Button, name) {
                    let place = button.rect();
                    if place.top() > rect.top() && !rect.contains_rect(place) {
                        findings.push(format!("{title}: {name} leaves the card: {place:?}"));
                    }
                }
            }
        }
        assert_eq!(findings, Vec::<String>::new());

        set_language(&LANGUAGES[0]);
        harness.state_mut().card = cards()[0];
        harness.run();
        for words in english {
            assert!(harness.query_by_label(words).is_some(), "{words}");
        }
    }
}

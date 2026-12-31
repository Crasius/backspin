//! The app's own words, pictures, controls and lists.

use backspin::prelude::*;

use crate::Gallery;
use crate::specimen::{Specimen, specimen};

pub(crate) const ALL: &[Specimen] = &[
    specimen!(text, "Text"),
    specimen!(small, "Small"),
    specimen!(label, "Label"),
    specimen!(heading, "Heading"),
    specimen!(lead, "Lead"),
    specimen!(title, "Title"),
    specimen!(display, "Display"),
    specimen!(piece, "Pieces of a line"),
    specimen!(time_text, "Time"),
    specimen!(tones, "Tones").of("tone"),
    specimen!(chip, "Chip"),
    specimen!(stat, "Stat"),
    specimen!(icon, "Icon"),
    specimen!(sign, "Sign"),
    specimen!(picture, "Picture"),
    specimen!(letters, "Letters"),
    specimen!(qr, "QR code"),
    specimen!(progress, "Progress"),
    specimen!(skeleton, "Skeleton"),
    specimen!(empty, "Empty"),
    specimen!(flash, "Flash"),
    specimen!(button, "Button"),
    specimen!(button_primary, "Primary button").of("primary"),
    specimen!(button_quiet, "Quiet button").of("quiet"),
    specimen!(button_danger, "Danger button").of("danger"),
    specimen!(button_icon, "Button with an icon").of("button"),
    specimen!(button_icon_alone, "Icon button").of("button"),
    specimen!(button_busy, "Busy button").of("busy"),
    specimen!(link, "Link"),
    specimen!(menu, "Menu"),
    specimen!(toggle, "Toggle"),
    specimen!(switch, "Switch"),
    specimen!(check, "Check"),
    specimen!(tick, "Tick"),
    specimen!(field, "Field"),
    specimen!(text_field, "Text field"),
    specimen!(text_area, "Text area").of("lines"),
    specimen!(secret_field, "Secret field"),
    specimen!(tokens, "Tokens"),
    specimen!(opener, "Opener"),
    specimen!(finder, "Finder"),
    specimen!(number, "Number"),
    specimen!(slider, "Slider"),
    specimen!(rate, "Rate"),
    specimen!(hour, "Hour"),
    specimen!(select, "Select"),
    specimen!(segments, "Segments"),
    specimen!(tabs, "Tabs"),
    specimen!(picker, "Picker"),
    specimen!(options, "Options"),
    specimen!(sentence, "Sentence").room(560.0, 200.0),
    specimen!(board, "Board").room(480.0, 300.0),
    specimen!(card, "Card"),
    specimen!(section, "Section"),
    specimen!(setting, "Setting").room(480.0, 300.0),
    specimen!(message, "Message").room(480.0, 300.0),
    specimen!(figures, "Figures").room(480.0, 300.0),
    specimen!(meter, "Meter").room(480.0, 300.0),
    specimen!(level, "Level").room(480.0, 300.0),
    specimen!(divider, "Divider"),
    specimen!(list, "List").room(380.0, 170.0),
    specimen!(list_head, "List with a head").of("head").room(380.0, 170.0),
    specimen!(item, "Item"),
    specimen!(shelf, "Shelf"),
    specimen!(clip_grid, "Clip grid").room(620.0, 300.0),
    specimen!(player, "Player").room(480.0, 330.0),
];

/// Words and signs.
impl Gallery {
    fn text(&self) -> View {
        text("Pick a clip on the wall, and its match opens beside it with every moment you saved.")
    }

    fn small(&self) -> View {
        small("A clip is kept for 30 days, a favourite for good.")
    }

    fn label(&self) -> View {
        label("Microphone")
    }

    fn heading(&self) -> View {
        heading("Your best round")
    }

    fn lead(&self) -> View {
        lead("Send to a friend")
    }

    fn title(&self) -> View {
        title("Matches")
    }

    fn display(&self) -> View {
        display("48 : 13")
    }

    fn piece(&self) -> View {
        text((
            piece("Ace").strong().ink(Tone::Good),
            " on Harbor with ",
            piece("4 HP").underlined(),
        ))
    }

    fn time_text(&self) -> View {
        text(("The ace is at ", time_text(millis(14_250)).decimals(2)))
    }

    fn tones(&self) -> View {
        row((
            text("Saved").tone(Tone::Good),
            text("Nearly full").tone(Tone::Warning),
            text("Not sent").tone(Tone::Bad),
        ))
    }

    fn chip(&self) -> View {
        row((chip("Ranked"), chip("Victory").tone(Tone::Good), chip("Late").icon(Icon::CLOCK)))
    }

    fn stat(&self) -> View {
        stat("12 / 3 / 9", "K / D / A")
    }

    fn icon(&self) -> View {
        icon(Icon::TROPHY)
    }

    fn sign(&self) -> View {
        let ace = Moment { label: "Ace".into(), icon: Some(Icon::STAR), ..Moment::default() };
        sign(&ace)
    }

    fn picture(&self) -> View {
        picture(asset("pictures/dusk.png")).width(240.0).ratio(16.0 / 9.0)
    }

    fn letters(&self) -> View {
        picture(letters("Nova Quill")).size(48.0).round()
    }

    fn qr(&self) -> View {
        qr("https://example.com/clip/8Jk2").size(140.0)
    }

    fn progress(&self) -> View {
        progress(0.42)
    }

    fn skeleton(&self) -> View {
        skeleton().height(14.0)
    }

    fn empty(&self) -> View {
        empty(Icon::TROPHY, "No matches yet", "Play one, and it stands here with its clips.")
    }

    fn flash(&self) -> View {
        flash("Saved", 1)
    }
}

/// What a click does something with.
impl Gallery {
    fn button(&self) -> View {
        button("Export").on_click(Self::save)
    }

    fn button_primary(&self) -> View {
        button("Make a video").primary().on_click(Self::save)
    }

    fn button_quiet(&self) -> View {
        button("Later").quiet().on_click(Self::save)
    }

    fn button_danger(&self) -> View {
        button("Delete all").danger().on_click(Self::save)
    }

    fn button_icon(&self) -> View {
        button("Copy").icon(Icon::COPY).on_click(Self::save)
    }

    fn button_icon_alone(&self) -> View {
        button("").icon(Icon::ARROW_CLOCKWISE).quiet().hint("Reload").on_click(Self::save)
    }

    fn button_busy(&self) -> View {
        button("Sending").busy(true)
    }

    fn link(&self) -> View {
        link("How it works", "https://example.com")
    }

    fn menu(&self) -> View {
        menu(
            "More",
            [
                entry("Rename", Self::save).icon(Icon::PENCIL_SIMPLE).key("F2"),
                entry("Pinned", Self::save).checked(true),
                entry("Share", Self::save).disabled("No clip in it"),
                separator(),
                entry("Delete", Self::save).danger(),
            ],
        )
    }

    fn opener(&self) -> View {
        opener("Search clips", "Ctrl+K").on_click(Self::save)
    }
}

/// What follows a value.
impl Gallery {
    fn toggle(&self) -> View<bool> {
        toggle(&self.is_off).hint("Sound")
    }

    fn switch(&self) -> View<bool> {
        switch(true).named("Sound")
    }

    fn check(&self) -> View<bool> {
        check("With my voice", &self.is_off)
    }

    fn tick(&self) -> View<bool> {
        tick("Aces", false).icon(Icon::FOLDER_SIMPLE).hue(0)
    }

    fn field(&self) -> View<String> {
        field(&self.search).placeholder("Search").icon(Icon::MAGNIFYING_GLASS)
    }

    fn text_field(&self) -> View<String> {
        text_field("").placeholder("New collection").on_submit(Self::typed)
    }

    fn text_area(&self) -> View<String> {
        field(&self.name).lines(3).named("Note")
    }

    fn secret_field(&self) -> View {
        card(setting("Access key", secret_field(&self.key)))
    }

    fn tokens(&self) -> View<String> {
        tokens(["ace", "harbor"]).placeholder("Add a tag").on_submit(Self::typed)
    }

    fn finder(&self) -> View<String> {
        finder(&self.search, (item("Harbor", ()).trailing(12), item("Harbor at night", ())))
            .placeholder("Map or clip")
    }

    fn number(&self) -> View<f64> {
        number(&self.days, 1.0..=365.0).unit("days").named("Keep for")
    }

    fn slider(&self) -> View<f64> {
        slider(&self.volume, 0.0..=100.0).unit("%").named("Volume")
    }

    fn rate(&self) -> View<f64> {
        rate(&self.upload, 1_000_000.0..=1_000_000_000.0).named("Upload")
    }

    fn hour(&self) -> View<f64> {
        hour(20 * 60).named("From")
    }

    fn select(&self) -> View<usize> {
        select(["Speakers", "Headset"], 0).hint("Device")
    }

    fn segments(&self) -> View<usize> {
        segments(["Low", "Medium", "High"], &self.quality)
    }

    fn tabs(&self) -> View<usize> {
        tabs(["Overview", "Teams", "Clips"], &self.tab)
    }

    fn picker(&self) -> View<Picked> {
        let rows = [
            pick_row("aces", "Aces", true).detail("12 clips"),
            pick_row("clutches", "Clutches", None).detail("1 of 3"),
            pick_row("funny", "Funny moments", false).icon(Icon::STAR),
        ];
        picker("Search or type a new name", rows)
            .on_pick(Self::picked)
            .on_create(|name| format!("Create “{name}”"), Self::typed)
    }

    fn options(&self) -> View<Picked> {
        options([
            pick_choice("quality", "Quality", ["Original", "Small"], 0),
            pick_row("sound", "With my voice", true),
            pick_action("copy", "Copy the link"),
        ])
    }

    fn sentence(&self) -> View<Picked> {
        let phrases = [
            phrase("game", ("from", "Ember Arena"), "Game"),
            phrase("since", ("since", "Monday"), "Time"),
        ];
        sentence("Clips", phrases, button("").icon(Icon::X).quiet().hint("Clear"))
    }

    fn board(&self) -> View<Placed> {
        let key = || Drawing::new(1.0, 1.0).rect([0.0, 0.0], [1.0, 1.0], 0.1, Tone::Accent);
        let parts = [
            board_part(("w", "W"), [180.0, 40.0], [60.0, 60.0], key()),
            board_part(("a", "A"), [110.0, 110.0], [60.0, 60.0], key()),
            board_part(("d", "D"), [250.0, 110.0], [60.0, 60.0], key()),
        ];
        board([420.0, 210.0], parts).step(10.0).picked("a")
    }
}

/// What holds others, and lists of them.
impl Gallery {
    fn card(&self) -> View {
        card((label("Nova Quill"), small("Played 14 matches with you")))
    }

    fn section(&self) -> View {
        section("Sound", (check("Game", &self.is_on), check("Microphone", &self.is_off)))
    }

    fn setting(&self) -> View {
        card((
            setting("Save a clip for every kill", toggle(&self.is_on)),
            setting("Keep for", number(&self.days, 1.0..=365.0).unit("days")),
        ))
    }

    fn message(&self) -> View {
        card((
            setting("Address", text_field("https://example.com")),
            message("Nobody answers there").tone(Tone::Bad).fix(button("Try again")),
        ))
    }

    fn figures(&self) -> View {
        card(figures([figure(3, "Waiting"), figure(128, "Uploaded"), figure(None, "Failed")]))
    }

    fn meter(&self) -> View {
        card(meter(0.25, "Uploading Last stand").detail("3 of 12"))
    }

    fn level(&self) -> View {
        card((setting("Used", text("412 of 1,000 GB")), level(0.41)))
    }

    fn divider(&self) -> View {
        column((text("Above"), divider(), text("Below")))
    }

    fn list(&self) -> View {
        list(10_000, 32.0, |at| {
            row((label(format!("Match {}", 10_000 - at)), spacer(), small("21:40")))
        })
    }

    fn list_head(&self) -> View {
        let line =
            |at: usize| row((label(format!("Match {}", 10_000 - at)), spacer(), small("21:40")));
        list(10_000, 32.0, line).head(row((small("Match"), spacer(), small("Time"))))
    }

    fn shelf(&self) -> View {
        let names = Shelf {
            one: "Film".into(),
            all: "All films".into(),
            show: "Show films".into(),
            hide: "Hide films".into(),
            naming: "Name of the film".into(),
        };
        shelf(names, (item("Best of May", ()).trailing(9), item("Night games", ()).trailing(4)))
    }

    fn item(&self) -> View {
        item("Ember Arena", (item("Aces", ()).trailing(12), item("Clutches", ()).trailing(3)))
            .icon(Icon::FOLDER_SIMPLE)
            .trailing(15)
    }

    fn clip_grid(&self) -> View {
        clip_grid([ClipId(1), ClipId(2)])
    }

    fn player(&self) -> View {
        player(ClipId(1)).height(280.0)
    }
}

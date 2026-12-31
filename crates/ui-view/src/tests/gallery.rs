//! Every kind of node on the pages of a played add-on, written as one writes an add-on. With
//! `BSP_SHOTS` set the pages are kept as pictures, to be looked at beside the app's own.
#![expect(
    clippy::unused_self,
    clippy::unused_async,
    clippy::unused_async_trait_impl,
    reason = "handlers and painters are methods, as in any add-on; here nothing comes of them"
)]

use backspin::contract::clip::ClipId;
use backspin::contract::place::{Place, Subject};
use backspin::contract::view::Node;
use backspin::prelude::*;
use backspin::test::TestApp;

/// What the controls are bound to.
#[derive(Default)]
pub(crate) struct Gallery {
    is_on: State<bool>,
    is_off: State<bool>,
    words: State<String>,
    volume: State<f64>,
    days: State<f64>,
    way: State<usize>,
    tab: State<usize>,
}

impl Addon for Gallery {
    fn setup(app: &mut Setup<Self>) {
        app.page("controls", "Controls", Self::controls);
        app.page("words", "Words", Self::text_page);
        app.page("settings", "Settings", Self::settings_page);
        app.page("states", "States", Self::states);
        app.page("matches", "Matches", Self::matches);
        app.page("sheet", "Sheet", Self::pick_page);
        app.page("layout", "Layout", Self::layout_page);
        app.page("all", "League companion", Self::all);
        app.page("beside", "Friends", Self::friends);
        app.opens("beside");
        app.rail("Collections", Self::rail);
    }

    fn started(&self) {
        self.is_on.set(true);
        self.volume.set(80.0);
        self.days.set(30.0);
        self.way.set(1);
    }
}

const NAMES: [(&str, &str, bool); 6] = [
    ("Ahri", "Ranked Solo · 31 min · yesterday", true),
    ("Miss Fortune", "Normal · 24 min · yesterday", false),
    ("Jarvan IV", "Ranked Solo · 38 min · Sunday", true),
    ("Dr. Mundo", "ARAM · 19 min · Sunday", true),
    ("Kai'Sa", "Ranked Flex · 42 min · Saturday", false),
    ("Lee Sin", "Ranked Solo · 27 min · Friday", true),
];

const LONG: &str = "Every match of the last thirty days with its clips. A click on one shows its \
                    build, both teams and the moments you saved, and puts its clips on the wall. \
                    What you type in a note stays with the clip, also on another PC.";

/// Each kind of thing a user can do; nothing comes of it here.
impl Gallery {
    fn nothing(&self) {}

    fn named(&self, _: String) {}

    fn picked(&self, _: Picked) {}

    fn chosen(&self, _: usize) {}

    async fn dropped(&self, _: Vec<ClipId>) -> Result {
        Ok(())
    }

    fn carried(&self, _: Carried) {}

    fn controls(&self) -> View {
        let reload = button("").icon(Icon::ARROW_CLOCKWISE).quiet().hint("Reload");
        column((
            row((
                title("Controls"),
                spacer(),
                reload.on_click(Self::nothing),
                button("Save").primary().on_click(Self::nothing),
            )),
            row((
                button("Export").icon(Icon::EXPORT).on_click(Self::nothing),
                button("Later").quiet().on_click(Self::nothing),
                button("Delete all").danger().icon(Icon::TRASH).on_click(Self::nothing),
                button("Sending").busy(true),
                button("Send").disabled("Type the address of the channel first"),
                link("How it works", "https://example.com"),
            )),
            row((
                field(&self.words).placeholder("Search").icon(Icon::MAGNIFYING_GLASS).width(220.0),
                select(["Mirage", "Inferno", "Nuke"], 1).hint("Map").on_change(Self::chosen),
                segments(["All", "Won", "Lost"], &self.way),
                menu("More", Self::entries()),
            )),
            row((
                toggle(&self.is_on).hint("Sound"),
                toggle(&self.is_off).hint("Music"),
                check("Only mine", &self.is_on),
                check("With deaths", &self.is_off),
                number(&self.days, 1.0..=365.0).unit("days").hint("Days"),
                slider(&self.volume, 0.0..=100.0).step(5.0).unit("%").hint("Volume"),
            )),
            text_field("Played with Nils and Mara.\nWe lost pistol and won the map.")
                .lines(4)
                .hint("Note")
                .on_change(Self::named),
            tabs(["Overview", "Teams", "Timeline", "Clips"], &self.tab),
            card((
                label("A card"),
                small("What stands here belongs together."),
                row((
                    chip("Ranked"),
                    chip("Victory").tone(Tone::Good),
                    chip("Defeat").tone(Tone::Bad),
                    chip("New").tone(Tone::Accent),
                    chip("Late").tone(Tone::Warning).icon(Icon::CLOCK),
                )),
            )),
        ))
    }

    fn entries() -> [Entry; 6] {
        let shelves = [entry("Aces", Self::nothing), entry("Clutches", Self::nothing)];
        [
            entry("Rename", Self::nothing).key("F2").icon(Icon::PENCIL_SIMPLE),
            entry("Pinned", Self::nothing).checked(true),
            separator(),
            Group::own("shelves", "Move to").of(shelves),
            entry("Share", Self::nothing).disabled("No clip in it"),
            entry("Delete", Self::nothing).danger().icon(Icon::TRASH).key("Ctrl+D"),
        ]
    }

    fn text_page(&self) -> View {
        let no_room = heading("With a long name that has no room and is cut at its end").grow();
        column((
            display("48 : 13"),
            title("A title of a page"),
            text(LONG),
            heading("A heading"),
            text(LONG).muted(),
            label("A name"),
            small("And what is said about it, one step back and a little smaller."),
            row((title("Matches"), small("14 of 210"))),
            row((no_room, small("3 clips"))).width(320.0),
            text("Good news").tone(Tone::Good),
            text("Something is wrong here").tone(Tone::Bad),
            row((
                icon(Icon::TROPHY).tone(Tone::Accent),
                icon(Icon::CLOCK).muted(),
                picture(asset("ahri")).size(40.0).round().hint("Ahri"),
                picture(asset("jarvan")).size(40.0).hint("Jarvan IV"),
                picture(asset("missing")).size(40.0).round().hint("Miss Fortune"),
                picture(letters("Lee Sin")).size(40.0),
                picture(asset("loading")).size(40.0),
            )),
        ))
    }

    fn settings_page(&self) -> View {
        let reset = button("").icon(Icon::ARROW_COUNTER_CLOCKWISE).quiet().hint("Reset");
        let devices = select(["Speakers", "Headset"], 0).on_change(Self::chosen);
        column((
            section(
                "Clips",
                (
                    setting("Save a clip for every kill", toggle(&self.is_on)),
                    setting("Name", field(&self.words).placeholder("Aces of {month}")).hint(
                        "What a new collection is called. {month} becomes the month it is made in.",
                    ),
                    setting("Keep for", number(&self.days, 1.0..=365.0).unit("days")),
                    setting("Quality", segments(["Low", "Medium", "High"], &self.way)),
                ),
            ),
            section(
                "Sound",
                (
                    setting("Volume", slider(&self.volume, 0.0..=100.0).unit("%")),
                    setting("Device", devices).hint("Where the sound of a kill is played."),
                    setting("Test", button("Play").icon(Icon::PLAY).on_click(Self::nothing)),
                    setting("Quieter while someone talks", toggle(&self.is_off))
                        .disabled("Your device cannot do this"),
                ),
            )
            .tools(reset.on_click(Self::nothing)),
        ))
    }

    fn states(&self) -> View {
        let gold = vec![[10.0, 70.0], [70.0, 40.0], [130.0, 55.0], [200.0, 20.0], [290.0, 30.0]];
        let chart = Drawing::new(300.0, 90.0)
            .rect([0.0, 0.0], [300.0, 90.0], 6.0, Color::Surface)
            .line(gold, 2.0, Tone::Accent)
            .circle([200.0, 20.0], 4.0, Tone::Good);
        let waiting = card((
            skeleton().height(14.0).width(120.0),
            skeleton().height(10.0),
            skeleton().height(10.0).width(90.0),
        ));
        let first = "Play a match and it stands here with its clips.";
        column((
            row((
                stat("12 / 3 / 9", "K / D / A"),
                stat("7.0", "KDA"),
                stat("214", "CS").tone(Tone::Good),
                stat("1 204", "Damage per minute"),
            ))
            .gap(Space::Large),
            grid(
                3,
                (
                    card((label("Uploading"), progress(0.42), small("42 % · 18 s left"))),
                    card((label("Reading"), progress(None), small("The first time takes a while"))),
                    waiting,
                ),
            ),
            row((
                qr("https://backspin-clips.com/s/8Jk2"),
                column((
                    heading("On your phone"),
                    text("Point its camera at the code. The page works for an hour."),
                ))
                .grow(),
                drawing(chart).hint("Gold over time"),
            )),
            divider(),
            empty(Icon::TROPHY, "No matches yet", first),
        ))
    }

    fn row_of(at: usize, is_picked: bool) -> View {
        let (name, line, is_won) = NAMES[at % NAMES.len()];
        let (word, tone) = if is_won { ("Victory", Tone::Good) } else { ("Defeat", Tone::Bad) };
        let kda = format!("{} / {} / {}", at % 17, at % 7, at % 11);
        row((
            picture(asset(name)).size(36.0).round().hint(name),
            column((
                row((label(name).one_line(), small(word).tone(tone))).gap(Space::Small),
                small(line).muted().one_line(),
            ))
            .gap(Space::None)
            .grow(),
            column((label(kda).number(), small("21:40").muted()))
                .gap(Space::None)
                .align(Align::End),
        ))
        .selected(is_picked)
        .on_click(Self::nothing)
    }

    fn matches(&self) -> View {
        let player = |(at, (name, ..)): (usize, &(&'static str, &str, bool))| {
            row((
                picture(asset(*name)).size(28.0).round().hint(*name),
                label(*name),
                text(format!("{} / 3 / 9", at * 5)),
                (at % 2 == 0).then(|| chip("MVP").tone(Tone::Accent)),
                small(format!("{} CS", 9 + at * 47)),
            ))
        };
        let players: Vec<View> = NAMES.iter().enumerate().map(player).collect();
        let search = field(&self.words).placeholder("Champion").icon(Icon::MAGNIFYING_GLASS);
        let copy = button("").icon(Icon::COPY).quiet().hint("Copy the result");
        let detail = scroll((
            row((
                picture(asset("Miss Fortune")).size(56.0).round(),
                column((title("Miss Fortune"), text("Normal · 24 min").muted())).gap(Space::None),
                spacer(),
                copy.on_click(Self::nothing),
            )),
            row((stat("12 / 3 / 9", "K / D / A"), stat("214", "CS"))).gap(Space::Large),
            section("Clips", clip_grid([ClipId(1), ClipId(2)])),
            section("Blue team", table(players)),
        ));
        column((
            row((title("Matches"), spacer(), small("14 matches · 9 won").muted())),
            row((search.width(240.0), segments(["All", "Won", "Lost"], &self.way))),
            split(0.42, list(200, 60.0, |at| Self::row_of(at, at == 1)), detail).grow(),
        ))
        .grow()
    }

    fn pick_page(&self) -> View {
        let rows = [
            pick_row("aces", "Aces", true).detail("12 clips").group("Last used"),
            pick_row("clutch", "Clutches", None).detail("1 of 3").group("Last used"),
            pick_row("fun", "Funny moments", false).group("All").icon(Icon::STAR),
            pick_row("mirage", "Mirage smokes", false).group("All"),
            pick_row("nils", "With Nils", false).group("All"),
        ];
        column((
            heading("Add to collections"),
            picker("Search or type a new name", rows)
                .on_pick(Self::picked)
                .on_create(|name| format!("Create “{name}”"), Self::named),
            row((spacer(), button("Done").primary().on_click(Self::nothing))),
        ))
        .max_width(420.0)
    }

    fn layout_page(&self) -> View {
        let card_of = |name: &str| {
            card((label(name), small("Two lines that say what it is about, and why it is here.")))
        };
        let words = ["Ace", "Clutch", "Wallbang", "No scope", "Flick", "Spray", "Ninja defuse"];
        let more = ["Knife", "Through smoke", "Last bullet", "Four in a row", "Jump shot"];
        let pick = |name: &str, what: &str| {
            card((label(name), small(what))).on_click(Self::nothing).grow()
        };
        column((
            grid(3, ["Fragmovie", "Montage", "Short"].map(card_of)),
            wrap(words.into_iter().chain(more).map(chip).collect::<Vec<_>>()),
            row((
                pick("Picked", "It has the ring.").selected(true),
                pick("Not picked", "A click picks it."),
                pick("Cannot be used", "It says why.").disabled("Only with a subscription"),
            )),
            stack((
                picture(asset("cover")).height(160.0).grow(),
                row(chip("0:42")).align(Align::End),
                button("Play").icon(Icon::PLAY).primary().align(Align::Center),
            )),
            row((button("Left"), spacer(), button("Middle"), spacer(), button("Right"))),
        ))
    }

    fn rail(&self) -> View {
        let line = |name: &'static str, count: u32| {
            let tool = button("").icon(Icon::PLUS).quiet().hint("New inside");
            item(name, ())
                .trailing(count)
                .shows(name, name, || [])
                .drags(name)
                .on_rename(Self::named)
                .takes_clips(|count| format!("Add {count} to {name}"), Self::dropped)
                .takes_items(format!("Move into {name}"), Self::carried)
                .takes_beside("Move here")
                .menu([
                    entry("Rename", Self::nothing).key("F2"),
                    entry("Delete", Self::nothing).danger(),
                ])
                .tools(tool.on_click(Self::nothing))
        };
        let old = item("Old", line("2024", 9)).closed();
        column((
            line("Aces", 12).icon(Icon::STAR),
            item("Counter-Strike 2", (line("Clutches", 3), line("Mirage", 40), old))
                .trailing(52)
                .icon(Icon::FOLDER_SIMPLE),
            line("With Nils and Mara and everybody else from the club", 1207)
                .icon(Icon::FOLDER_SIMPLE),
        ))
    }

    /// One page with every kind of node: the picture of the documentation.
    fn all(&self) -> View {
        let head = row((
            picture(letters("League Companion")).size(40.0),
            column((title("League companion"), small("14 matches · 9 won · last played today")))
                .gap(Space::Tiny),
            spacer(),
            segments(["All", "Ranked", "ARAM"], &self.way),
            menu("More", Self::entries()),
            button("Make a video").icon(Icon::FILM_STRIP).primary().on_click(Self::nothing),
        ));
        column((
            head,
            tabs(["Match", "Champions", "Builds", "Season"], &self.tab),
            split(0.63, self.match_side(), scroll(self.tool_side())).grow(),
        ))
        .grow()
    }

    fn match_side(&self) -> View {
        let count = |word: &str, count: u32| chip(format!("{count} {word}"));
        let facts = column((
            row((
                picture(asset("Ahri")).size(48.0).round().hint("Ahri"),
                column((
                    row((heading("Ahri"), chip("Victory").tone(Tone::Good))).gap(Space::Small),
                    small("Ranked Solo · 31 min · today 21:40"),
                ))
                .gap(Space::Tiny),
            )),
            row((
                stat("12 / 3 / 9", "K / D / A"),
                stat("214", "CS"),
                stat("7.0", "KDA").tone(Tone::Good),
            ))
            .gap(Space::Large),
            drawing(Self::gold()).hint("Gold over time"),
            wrap((count("kills", 12), count("towers", 3), count("dragons", 2), count("wards", 21))),
            text("You were ahead from the first dragon on and closed it with an ace at the Baron."),
        ))
        .grow();
        let search = field(&self.words).placeholder("Champion").icon(Icon::MAGNIFYING_GLASS);
        column((
            row((player(ClipId(7)).width(420.0).height(236.0), facts))
                .align(Align::Start)
                .gap(Space::Large),
            section("Clips of this match", clip_grid([ClipId(1), ClipId(2), ClipId(3), ClipId(9)])),
            row((
                section("Blue team", table(Self::players(true))).grow(),
                section("Red team", table(Self::players(false))).grow(),
            ))
            .align(Align::Start)
            .gap(Space::Large),
            divider(),
            row((heading("Match history"), small("210 matches"), spacer(), search.width(220.0))),
            list(210, 56.0, |at| Self::row_of(at, at == 0)),
        ))
        .grow()
    }

    fn gold() -> Drawing {
        let own = [58.0, 52.0, 55.0, 40.0, 44.0, 30.0, 24.0, 27.0, 14.0];
        let points = (0_u8..).zip(own).map(|(at, y)| [8.0 + f32::from(at) * 48.0, y]).collect();
        let mut chart = Drawing::new(400.0, 84.0);
        for y in [14.0, 38.0, 62.0] {
            chart = chart.line(vec![[0.0, y], [400.0, y]], 1.0, Color::Line);
        }
        let mut chart =
            chart.line(points, 2.0, Tone::Accent).circle([392.0, 14.0], 4.0, Tone::Accent);
        for (at, minute) in (0_u8..).zip(["0", "10", "20", "31 min"]) {
            let align = if at == 3 { Anchor::RightTop } else { Anchor::LeftTop };
            let at = [f32::from(at) * 133.3, 70.0];
            chart = chart.shape(Shape::Text {
                at,
                text: minute.into(),
                size: 11.0,
                color: Color::Muted,
                align,
            });
        }
        chart
    }

    fn players(is_blue: bool) -> Vec<View> {
        let skip = usize::from(!is_blue);
        let player = |(at, (name, ..)): (usize, &(&'static str, &str, bool))| {
            let (kills, deaths) = ((at * 7 + 5 * skip) % 13, (at * 5 + skip) % 8);
            row((
                picture(asset(*name)).size(28.0).round().hint(*name),
                label(*name),
                text(format!("{kills} / {deaths} / 9")),
                (at == 0).then(|| icon(Icon::TROPHY).tone(Tone::Accent).hint("Best of the team")),
                small(format!("{} CS", 9 + at * 47)),
            ))
        };
        NAMES.iter().skip(skip).take(5).enumerate().map(player).collect()
    }

    fn friends(&self) -> View {
        card(row((
            picture(asset("Mara")).size(28.0).round().hint("Mara"),
            column((label("Mara played this match too"), small("Her clip starts at 28:04")))
                .gap(Space::None)
                .grow(),
            button("Show").on_click(Self::nothing),
        )))
    }

    fn tool_side(&self) -> View {
        let cover = stack((
            picture(asset("cover")).height(150.0).grow(),
            row(chip("0:42")).align(Align::End).pad(Space::Small),
            button("Play").icon(Icon::PLAY).primary().align(Align::Center),
        ));
        let waiting = card((
            skeleton().height(14.0).width(120.0),
            skeleton().height(10.0),
            skeleton().height(10.0).width(90.0),
        ));
        let rows = [
            pick_row("aces", "Aces", true).detail("12 clips"),
            pick_row("clutch", "Clutches", None).detail("1 of 3"),
            pick_row("fun", "Funny moments", false).detail("4 clips").icon(Icon::STAR),
        ];
        let devices = select(["Speakers", "Headset"], 0).on_change(Self::chosen);
        column((
            section("Collections", self.rail()),
            section(
                "Add to",
                picker("Search or type a new name", rows)
                    .on_create(|name| format!("Create “{name}”"), Self::named),
            ),
            section(
                "Highlights",
                (
                    setting("Save a clip for every kill", toggle(&self.is_on)),
                    setting("Keep for", number(&self.days, 1.0..=365.0).unit("days")),
                    setting("Volume", slider(&self.volume, 0.0..=100.0).unit("%"))
                        .hint("How loud the game is under the music."),
                    setting("Play on", devices),
                ),
            ),
            text_field("The Baron fight at 28:10 belongs into the film.").lines(2).hint("Note"),
            row((check("With deaths", &self.is_off), check("Only mine", &self.is_on))),
            cover,
            grid(
                2,
                (card((label("Uploading"), progress(0.42), small("42 % · 18 s left"))), waiting),
            ),
            row((
                qr("https://backspin-clips.com/s/8Jk2").size(124.0),
                column((
                    heading("On your phone"),
                    text("Point its camera at the code."),
                    link("Open the page", "https://backspin-clips.com"),
                ))
                .grow(),
            )),
            region("beside"),
            empty(Icon::USERS, "Nobody to compare with", "Add a friend and see both of you here."),
        ))
        .pad(Space::Small)
    }
}

/// The tree of a page.
pub(crate) fn page(id: &str) -> Node {
    TestApp::<Gallery>::named("sample").page(id).tree().clone()
}

/// The tree of the list on the left of the wall.
pub(crate) fn rail() -> Node {
    TestApp::<Gallery>::new().place(&Place::Rail, Subject::None).tree().clone()
}

/// What another add-on shows on the page that has everything.
pub(crate) fn beside() -> Node {
    TestApp::<Gallery>::new().page("beside").tree().clone()
}

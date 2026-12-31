//! The examples of `places.md`.

use backspin::prelude::*;

type MatchId = u64;

#[derive(Default)]
struct Matches;

impl Addon for Matches {
    fn setup(app: &mut Setup<Self>) {
        app.page("matches", "Matches", Self::matches).icon(Icon::TROPHY);
        app.clip_menu("Send to Discord", Self::send).needs_video();
        app.clip_menu("Send to Discord", Self::send).group(group::SHARE);
        app.clip_menu("Add to collection", Self::collect)
            .key("C")
            .icon(Icon::STACK)
            .group(group::ORGANISE)
            .changes_clip()
            .for_many(|count| format!("Add {count} clips to collection"))
            .in_selection_bar("Collect", "Add to a collection (C)", |count| {
                format!("Add the {count} clips selected to a collection")
            });
        app.clip_entries("Share link", Self::links).group(group::SHARE).one_clip();
        app.clip_menu("NAS", Self::upload).group(group::UPLOADS).alone("Upload to the NAS");
        let backups = group::UPLOADS.sub("backups", "Backups");
        let export = Group::own("export", "Tables").icon(Icon::STACK);
        let friends = Group::named("friends", "Friends");
        app.clip_menu("Every hour", Self::upload).group(backups);
        app.clip_menu("As a table", Self::upload).group(export);
        app.clip_menu("Ask Ana", Self::upload).group(friends);
        app.clip_entries("Backups", Self::ways);
        app.opens("match");
        app.player_panel("Runs of this scenario", Self::panel);
        app.player_details("Tags", Self::tags).on_close(Self::leave);
        app.wall("kovaaks", "By scenario", Self::scenario, Self::heading);
        app.rail("Runs", Self::rail);
    }
}

impl Matches {
    fn matches(&self) -> View {
        let this_match = Match { id: 1 };
        column((title("Matches"), region("match").about(&this_match.id)))
    }

    fn send(&self, clip: Clip) {
        app::open_clip(clip.id);
    }

    fn collect(&self, _: Vec<Clip>) {}

    fn links(&self, _: &[Clip]) -> Vec<Entry> {
        let link = entry("Share link", Self::share.with(Quality::Best))
            .variants([
                entry("Original", Self::share.with(Quality::Best)).detail("1080p60").checked(true),
                entry("Small", Self::share.with(Quality::Small)).detail("720p60"),
            ])
            .note("Clips over 10 minutes are cut");
        vec![link]
    }

    fn share(&self, _: Quality) {}

    fn upload(&self, _: Clip) {}

    fn ways(&self, _: &[Clip]) -> Vec<Entry> {
        let backups = group::UPLOADS.sub("backups", "Backups");
        let daily = entry("Every day", Self::plan.with(1));
        vec![backups.of([daily, entry("Every week", Self::plan.with(7))])]
    }

    fn plan(&self, _: u32) {}

    fn panel(&self, clip: &Clip) -> Option<View> {
        let scenario = clip.session("scenario")?;
        let runs = clips::find().game(&clip.game).all();
        let runs = runs.iter().filter(|run| run.session("scenario") == Some(scenario));
        Some(column((heading(scenario), clip_grid(runs.map(|run| run.id)))))
    }

    fn best(&self) -> Vec<ClipId> {
        clips::find().tag("best").all().iter().map(|clip| clip.id).collect()
    }

    fn rail(&self) -> View {
        item("Best", ()).trailing(self.best().len()).shows("best", "Best clips", Self::best)
    }

    fn tags(&self, clip: &Clip) -> View {
        column(clip.tags.iter().map(chip).collect::<Vec<_>>()).into_view()
    }

    fn leave(&self) {}

    fn scenario(&self, clip: &Clip) -> Option<String> {
        clip.session("scenario").map(str::to_owned)
    }

    fn heading(&self, runs: &[&Clip]) -> Heading {
        let line = Drawing::new(96.0, 24.0).line(vec![[2.0, 21.0], [94.0, 3.0]], 2.0, Tone::Accent);
        Heading::new(runs[0].session("scenario").unwrap_or_default())
            .line(format!("{} runs", runs.len()))
            .drawing(line)
    }
}

#[derive(Clone, Copy)]
enum Quality {
    Best,
    Small,
}

struct Match {
    id: MatchId,
}

mod league {
    use backspin::prelude::*;

    use super::Match;

    #[derive(Default)]
    struct League;

    impl Addon for League {
        fn setup(app: &mut Setup<Self>) {
            // league-of-legends opens one ..
            app.opens("match");
        }
    }

    fn page(this_match: &Match) -> impl IntoView {
        // .. and says in its view what it is about
        region("match").about(&this_match.id)
    }
}

mod tips {
    use backspin::prelude::*;

    use super::MatchId;

    #[derive(Default)]
    struct Tips;

    impl Addon for Tips {
        fn setup(app: &mut Setup<Self>) {
            app.needs("league-of-legends", "1.2", "to show tips beside each match");
            app.beside("league-of-legends/match", Self::tips);
        }
    }

    impl Tips {
        fn tips(&self, id: MatchId) -> View {
            text(format!("Tips for match {id}")).into_view()
        }
    }
}

mod one_key {
    use backspin::prelude::*;

    #[derive(Default)]
    struct Sender;

    impl Addon for Sender {
        fn setup(app: &mut Setup<Self>) {
            app.clip_menu("Send", Self::send).action("send").key("Ctrl+Shift+D");
            app.command("Send the last clip", Self::send_last).action("send");
        }
    }

    impl Sender {
        fn send(&self, clip: Clip) {
            app::open_clip(clip.id);
        }

        fn send_last(&self) {
            if let Some(clip) = clips::find().all().first() {
                app::open_clip(clip.id);
            }
        }
    }
}

mod on_the_picture {
    use backspin::contract::package::SettingValue;
    use backspin::layer::{Film, Layer, Look, Row, Section, Slider, Spot, from_hex};
    use backspin::prelude::*;

    #[derive(Default)]
    struct Trails;

    impl Addon for Trails {
        fn setup(app: &mut Setup<Self>) {
            app.overlay("trail", "Trail", Self::paint).layer(layer());
            app.film("logo", "Logo", Film::Picture).icon(Icon::IMAGE).layer(Layer {
                spot: Spot { x: 8_800, y: 1_200, height: 1_500 },
                ..Layer::default()
            });
        }
    }

    /// What the user chose: the keys of the values are its fields.
    #[data]
    #[derive(Default)]
    #[serde(default)]
    struct Line {
        width: u8,
        colour: String,
    }

    fn layer() -> Layer {
        let look = |id: &str, width: f64, colour: &str| Look {
            id: id.to_owned(),
            label: id.to_owned(),
            values: [
                ("width".to_owned(), SettingValue::Number(width)),
                ("colour".to_owned(), SettingValue::Text(colour.to_owned())),
            ]
            .into(),
        };
        let width = Slider::new("width", (1.0, 8.0), 0.5).keeps(10.0).shows(1.0, "px");
        let rows = vec![Row::new("Width", width)];
        Layer {
            spot: Spot { x: 9_000, y: 8_100, height: 2_000 },
            looks: vec![look("Thin", 20.0, "#ffffff"), look("Bold", 60.0, "#4f8cff")],
            sections: vec![Section { label: "Line".to_owned(), rows, ..Section::default() }],
            ..Layer::default()
        }
    }

    impl Trails {
        fn paint(&self, _: &Clip, frame: &Frame) -> Drawing {
            let line = frame.look::<Line>();
            let [red, green, blue] = from_hex(&line.colour).unwrap_or_default();
            let width = f32::from(line.width) / 10.0 * frame.drawn.scale;
            let ends = vec![[0.0, 0.0], [frame.width, frame.height]];
            let colour = Color::Rgba(red, green, blue, 255);
            Drawing::new(frame.width, frame.height).line(ends, width, colour)
        }
    }
}

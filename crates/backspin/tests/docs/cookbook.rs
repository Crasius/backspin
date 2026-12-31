//! The examples of `cookbook.md`.

use backspin::prelude::*;

#[derive(Settings)]
struct Prefs {
    /// Write the clip's title into the message
    #[setting(default = true)]
    with_title: bool,
    /// Longest video
    /// Longer ones are cut at the end.
    #[setting(range = 15..=300, default = 60, unit = "s")]
    longest: u32,
    /// Webhook address
    webhook: Secret,
}

#[derive(Settings)]
struct Film {
    /// Order
    order: Order,
}

#[derive(Choices, Clone, Copy, Default)]
enum Order {
    /// The best last
    #[default]
    Best,
    /// As they happened
    Time,
}

#[fact]
struct Sent {
    at: Time,
}

#[fact]
struct Playing {
    map: String,
}

#[data]
struct Match {
    id: u64,
}

#[derive(Default)]
struct Discord;

impl Addon for Discord {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.clip_menu("Send to Discord", Self::send).group(group::SHARE).needs_video();
        app.card(Self::face);
        app.on(Self::over);
        app.may_reach("discord.com", "to send the clip");
        app.may_reach("api.example.com", "to look up your matches");
        app.may(Permission::SendClips, "when you pick Send to Discord");
    }
}

impl Discord {
    async fn send(&self, clip: Clip) -> Result {
        let prefs = settings::<Prefs>();
        let job = jobs::start("Sending to Discord");
        http::post(&prefs.webhook).file("file", "clip.mp4", clip.video()).progress(&job).await?;
        clip.set_fact(&Sent { at: app::now() });
        app::tell("The clip is in your channel");
        Ok(())
    }

    fn face(&self, clip: &Clip) -> Option<CardFace> {
        let sent = clip.fact::<Sent>()?;
        Some(CardFace::new().badge(badge(Icon::EXPORT).hint(format!("Sent {}", sent.at.when()))))
    }

    fn sent_before(&self) -> Vec<Clip> {
        clips::find().with_fact::<Sent>().all()
    }

    async fn ask(&self) -> Result {
        app::confirm("Send this clip?", "Everyone in the channel can see it.", "Send").await?;
        Ok(())
    }

    async fn matches(&self) -> Result<Vec<Match>> {
        let matches: Vec<Match> = http::get("https://api.example.com/matches").await?.json()?;
        Ok(matches)
    }

    fn map_changed(&self) {
        recorder::now(&Playing { map: "Mirage".into() });
    }

    async fn best_of(&self, first: Clip, second: Clip) -> Result {
        let job = jobs::start("Making your video");
        let id = media::compose("Best of today")
            .clip(&first)
            .clip(&second)
            .fade_out(secs(1))
            .progress(&job)
            .make()
            .await?;
        app::open_clip(id);
        Ok(())
    }

    fn over(&self, own: MatchOver) {
        info(format!("won: {}", own.won));
    }

    fn tell(&self) {
        publish(MatchOver { won: true });
    }

    fn known(&self) -> usize {
        let matches = inject::<Riot>().matches.get();
        matches.len()
    }
}

#[event("league-of-legends/match-over")]
struct MatchOver {
    won: bool,
}

#[derive(Settings)]
struct Home {
    /// Webhook
    webhook: Secret,
}

#[derive(Default)]
struct Lamps;

impl Addon for Lamps {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Home>();
        app.may_reach_entered("webhook", "to switch your lamps");
        app.on(Self::saved);
    }
}

impl Lamps {
    async fn saved(&self, ClipSaved(clip): ClipSaved) -> Result {
        http::post(&settings::<Home>().webhook).json(&clip.title).await?;
        Ok(())
    }
}

#[derive(Default)]
struct Riot {
    matches: State<Vec<Match>>,
}

struct Phone {
    clip: Clip,
    address: State<Option<String>>,
}

impl Component for Phone {
    fn view(&self) -> View {
        let address = self.address.get();
        column((address.map(qr), button("Done").on_click(Self::done)))
    }

    /// Runs while the sheet is open, and ends where it waits when the user closes it.
    async fn run(&self) -> Result {
        let mut offer = files::offer(self.clip.video(), &self.clip.title).await?;
        self.address.set(Some(offer.url().to_owned()));
        offer.fetched().await
    }
}

impl Sheet for Phone {}

impl Phone {
    fn done(&self) {
        sheet::close();
    }
}

fn show(clip: Clip) {
    sheet::open("Send to your phone", Phone { clip, address: State::default() });
}

#[interface("backspin.tags/1")]
pub trait Tags {
    async fn add(&self, clips: Vec<ClipId>, tags: Vec<String>) -> Result;
}

#[derive(Default)]
struct MatchNotes;

impl Addon for MatchNotes {
    fn setup(app: &mut Setup<Self>) {
        app.page("notes", "Notes", Self::page);
        app.needs("league-of-legends", "1.2", "to show your notes beside each match");
        app.goes_with("organise", "1.0", "to put a match's clips into a collection");
    }
}

impl MatchNotes {
    fn page(&self) -> View {
        row((text("Too greedy"), self.collect_button()))
    }

    fn collect_button(&self) -> Option<View> {
        app::has("organise").then(|| button("Collect").on_click(Self::collect))
    }

    fn collect(&self) {}
}

async fn add_or_say(clips: Vec<ClipId>, tags: Vec<String>) -> Result {
    match Tags.add(clips, tags).await {
        Err(error) if error.is(FaultKind::Missing) => app::tell("Switch on an add-on with tags"),
        answer => answer?,
    }
    Ok(())
}

mod tests {
    use backspin::prelude::*;
    use backspin::test::{TestApp, clip};

    use super::{Discord, MatchNotes};

    #[test]
    fn another_add_on_brings_its_button_and_takes_it_along() {
        let mut app = TestApp::<MatchNotes>::new();
        assert!(!app.page("notes").sees("Collect"));
        app.has_addon("organise", "1.0");
        assert!(app.page("notes").sees("Collect"));
        app.loses_addon("organise");
        assert!(!app.page("notes").sees("Collect"));
        // One that has dropped what this one uses is as good as none.
        app.has_addon("organise", "2.0");
        assert!(!app.page("notes").sees("Collect"));
    }

    #[test]
    fn a_clip_goes_to_the_channel_and_says_so() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook", "https://discord.com/api/webhooks/1/x");
        app.answer_http(200, "");
        let ace = app.clip(Clip { title: "Ace".into(), ..clip("cs2") });

        app.pick("Send to Discord", [ace]);

        assert_eq!(app.requests()[0].url, "{webhook}");
        assert!(app.card(ace).unwrap().badges[0].hint.starts_with("Sent"));
    }

    #[test]
    fn a_channel_that_is_gone_is_said() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook", "https://discord.com/api/webhooks/1/x");
        app.answer_http(404, "Unknown webhook");
        let own = app.clip(clip("cs2"));

        app.pick("Send to Discord", [own]);

        assert_eq!(app.failed(), ["The server answered 404"]);
    }
}

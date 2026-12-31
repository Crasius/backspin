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
        app.clip_menu("Send or say", Self::send_or_say);
        app.clip_menu("Send from a dialog", Self::open_dialog);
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

    async fn send_or_say(&self, clip: Clip) -> Result {
        let webhook = settings::<Prefs>().webhook;
        let answer =
            http::post(&webhook).file("file", "clip.mp4", clip.video()).any_status().await?;
        match answer.status() {
            200..=299 => app::tell("The clip is in your channel"),
            401 | 404 => app::tell_warning("The webhook is gone. Enter a new one in the settings."),
            413 => app::tell_warning("The clip is too large for this channel."),
            other => bail!("The channel answered {other}"),
        }
        Ok(())
    }

    fn open_dialog(&self, clip: Clip) {
        sheet::open("Send to Discord", SendDialog::new(clip));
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

    fn over(&self, event: MatchOver) {
        info(format!("won: {}", event.won));
    }

    fn tell(&self) {
        publish(MatchOver { won: true });
    }

    fn known(&self) -> usize {
        let matches = inject::<Riot>().matches.get();
        matches.len()
    }
}

/// Sends a clip, and shows how far that is.
#[component]
struct SendDialog {
    clip: Clip,
    sending: State<Task>,
    part: State<f32>,
}

impl Component for SendDialog {
    fn view(&self) -> View {
        column((
            progress(self.part.get()),
            button("Send").on_click(Self::send),
            button("Stop").on_click(Self::stop),
        ))
    }
}

impl SendDialog {
    fn send(&self) {
        let work = send_to_channel(self.clip.clone(), self.part.clone());
        self.sending.set(spawn(work).while_shown());
    }

    fn stop(&self) {
        self.sending.get().stop();
    }
}

impl Sheet for SendDialog {}

async fn send_to_channel(clip: Clip, part: State<f32>) -> Result {
    let job = jobs::start("Sending to Discord");
    let webhook = settings::<Prefs>().webhook;
    let request = http::post(&webhook).file("file", "clip.mp4", clip.video());
    request.progress((&job, &part)).await?;
    Ok(())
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

#[component]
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
    sheet::open("Send to your phone", Phone::new(clip));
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
    use backspin::test::{Op, TestApp, clip};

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
    fn each_answer_has_words_of_its_own() {
        for (status, said) in [(404, "The webhook is gone"), (413, "The clip is too large")] {
            let mut app = TestApp::<Discord>::new();
            app.secret("webhook", "https://discord.com/api/webhooks/1/x");
            app.answer_http(status, "");
            let ace = app.clip(clip("cs2"));
            app.pick("Send or say", [ace]);
            assert!(
                app.did()
                    .iter()
                    .any(|op| matches!(op, Op::Tell { text, .. } if text.starts_with(said)))
            );
        }
    }

    #[test]
    fn closing_the_dialog_ends_what_it_sends() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook", "https://discord.com/api/webhooks/1/x");
        app.holds_up(|op| matches!(op, Op::Http(_)));
        let ace = app.clip(clip("cs2"));
        app.pick("Send from a dialog", [ace]);
        app.sheet().click("Send");
        assert_eq!(app.jobs(), ["Sending to Discord"]);
        app.close_sheet();
        assert_eq!(app.jobs(), Vec::<String>::new());
    }

    #[test]
    fn a_channel_that_is_gone_is_said() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook", "https://discord.com/api/webhooks/1/x");
        app.answer_http(404, "Unknown webhook");
        let ace = app.clip(clip("cs2"));

        app.pick("Send to Discord", [ace]);

        assert_eq!(app.failed(), ["The server answered 404"]);
    }
}

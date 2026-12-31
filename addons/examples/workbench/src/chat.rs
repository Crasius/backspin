//! A squad chat with a clip in a message, a name to click and a message that failed.
//! Shows `field`, a `piece` of text that is clicked, `pressable` and a `scroll` that follows.

use backspin::prelude::*;

use crate::page_intro;

#[derive(Clone, Debug)]
pub struct ChatMessage {
    id: u32,
    day: &'static str,
    author: &'static str,
    time: &'static str,
    body: String,
    mention: Option<&'static str>,
    clip: Option<ChatClip>,
    delivery: Delivery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delivery {
    Sent,
    Sending,
    Failed,
}

#[derive(Clone, Copy, Debug)]
struct ChatClip {
    title: &'static str,
    length: &'static str,
    game: &'static str,
}

fn first_messages() -> Vec<ChatMessage> {
    vec![
        ChatMessage {
            id: 1,
            day: "Yesterday",
            author: "Mira",
            time: "21:14",
            body: "Check out the hold on B site before we queue again.".into(),
            mention: Some("@Tobi"),
            clip: Some(ChatClip {
                title: "Mirage B Hold — 4K",
                length: "0:28",
                game: "Tactical Arena",
            }),
            delivery: Delivery::Sent,
        },
        ChatMessage {
            id: 2,
            day: "Yesterday",
            author: "Tobi",
            time: "21:16",
            body: "That second flick was clean, adding it to the weekly montage.".into(),
            mention: Some("@Mira"),
            clip: None,
            delivery: Delivery::Sent,
        },
        ChatMessage {
            id: 3,
            day: "Today",
            author: "Sven",
            time: "19:42",
            body: "Uploading the overtime clutch now — sound balance fixed.".into(),
            mention: None,
            clip: None,
            delivery: Delivery::Sending,
        },
        ChatMessage {
            id: 4,
            day: "Today",
            author: "You",
            time: "19:44",
            body: "Dropped the raw angle from mid window too.".into(),
            mention: Some("@Sven"),
            clip: None,
            delivery: Delivery::Failed,
        },
    ]
}

/// The messages of a squad, and the line to write one.
#[component]
pub struct Chat {
    #[default(first_messages())]
    messages: State<Vec<ChatMessage>>,
    draft: State<String>,
    shown_profile: State<Option<String>>,
    playing_clip: State<Option<String>>,
}

impl Component for Chat {
    fn view(&self) -> View {
        let messages = self.messages.get();
        let intro = page_intro(
            "Squad Clip Chat",
            "Share highlights, mention teammates and jump straight into clips.",
        );
        let header = row((intro.grow(), chip(format!("{} messages", messages.len()))))
            .pad(Space::Medium)
            .edge(Sides::bottom(1.0), Color::Line);

        let profile_banner = self.shown_profile.get().map(|name| profile_banner(&name));
        let clip_banner = self.playing_clip.get().map(|title| clip_banner(&title));
        column((
            header,
            profile_banner.map(|banner| column(banner).pad(Pads::of(16.0, 8.0))),
            clip_banner.map(|banner| column(banner).pad(Pads::of(16.0, 4.0))),
            scroll(column(message_feed(&messages)).gap(Space::Medium).pad(Space::Medium))
                .scrolls(Scrolls::down().following()),
            self.composer(),
        ))
        .gap(0.0)
    }
}

impl Chat {
    /// The line at the foot of the chat to write a message in.
    fn composer(&self) -> View {
        let draft = field(&self.draft)
            .placeholder("Message #squad-clips (Enter to send)")
            .on_submit(Self::send_message);
        let send = button("Send").primary().icon(Icon::ARROW_RIGHT).on_click(Self::send_draft);
        row((draft.grow(), send))
            .gap(Space::Small)
            .pad(Space::Medium)
            .fill(Color::Surface)
            .edge(Sides::top(1.0), Color::Line)
    }

    fn show_profile(&self, name: &'static str) {
        self.shown_profile.set(Some(name.to_owned()));
    }

    fn close_profile(&self) {
        self.shown_profile.set(None);
    }

    fn play_clip(&self, title: &'static str) {
        self.playing_clip.set(Some(title.to_owned()));
    }

    fn retry_message(&self, id: u32) {
        self.messages.update(|messages| {
            if let Some(failed) = messages.iter_mut().find(|message| message.id == id) {
                failed.delivery = Delivery::Sent;
            }
        });
    }

    fn send_draft(&self) {
        self.send_message(self.draft.get());
    }

    fn send_message(&self, draft: String) {
        let body = draft.trim().to_owned();
        if body.is_empty() {
            return;
        }
        self.messages.update(|messages| {
            let last_id = messages.iter().map(|message| message.id).max().unwrap_or(0);
            messages.push(ChatMessage {
                id: last_id + 1,
                day: "Today",
                author: "You",
                time: "19:45",
                body,
                mention: None,
                clip: None,
                delivery: Delivery::Sent,
            });
        });
        self.draft.set(String::new());
    }
}

fn profile_banner(name: &str) -> View {
    let words = small(format!("Showing profile for {name}"));
    let clear = button("Clear").quiet().on_click(Chat::close_profile);
    banner(Tone::Accent, (icon(Icon::USERS).size(14.0).ink(Tone::Accent), words.grow(), clear))
}

fn clip_banner(title: &str) -> View {
    let words = small(format!("Playing embedded clip: {title}"));
    banner(Tone::Good, (icon(Icon::PLAY).size(14.0).ink(Tone::Good), words.grow()))
}

fn banner(tone: Tone, content: impl Children) -> View {
    row(content)
        .gap(Space::Small)
        .pad(Pads::of(12.0, 6.0))
        .corners(Corners::Control)
        .fill(Color::Tone(tone).faded(0.12))
}

/// The messages, with a line wherever a new day begins.
fn message_feed(messages: &[ChatMessage]) -> Vec<View> {
    let mut feed = Vec::new();
    let mut last_day = "";
    for message in messages {
        if message.day != last_day {
            feed.push(day_divider(message.day));
            last_day = message.day;
        }
        feed.push(message_row(message));
    }
    feed
}

fn day_divider(day: &str) -> View {
    row((divider().grow(), small(day).muted(), divider().grow()))
        .gap(Space::Medium)
        .align(Align::Center)
}

fn message_row(message: &ChatMessage) -> View {
    let author_picture = if message.author == "You" {
        kit::avatar(message.author, None)
    } else {
        kit::presence(message.author, None, Tone::Good)
    };
    let header = row((label(message.author), small(message.time).muted())).gap(Space::Small);
    let clip = message.clip.map(clip_card);
    let bubble = column((header, message_body(message), clip, delivery_line(message)))
        .gap(6.0)
        .pad(Space::Medium)
        .corners(Corners::Card)
        .fill(Color::Surface)
        .edge(1.0, Color::Line)
        .when(message.delivery == Delivery::Sending, |look| look.opacity(0.68))
        .when(message.delivery == Delivery::Failed, |look| {
            let tint = Color::Tone(Tone::Bad).faded(0.08);
            look.edge(1.0, Tone::Bad).fill([Color::Surface, tint])
        });
    row((author_picture, bubble.grow())).gap(Space::Medium).align(Align::Start).key(message.id)
}

/// The words of a message. The name of who it is for is a piece of the text that can be clicked.
fn message_body(message: &ChatMessage) -> View {
    let Some(name) = message.mention else { return text(message.body.clone()) };
    let mention = piece(name)
        .strong()
        .ink(Tone::Accent)
        .fill(Color::Tone(Tone::Accent).faded(0.16))
        .on_click(Chat::show_profile.with(name));
    text((mention, " ", message.body.clone()))
}

/// What a message says while it is on its way and when it failed. A sent one says nothing.
fn delivery_line(message: &ChatMessage) -> Option<View> {
    match message.delivery {
        Delivery::Sent => None,
        Delivery::Sending => {
            let spinner = icon(Icon::CIRCLE_NOTCH).size(12.0).ink(Color::Muted);
            Some(row((spinner, small("Sending...").muted())).gap(4.0))
        }
        Delivery::Failed => {
            let warning = icon(Icon::WARNING_CIRCLE).size(14.0).ink(Tone::Bad);
            let retry = button("Try again").quiet().on_click(Chat::retry_message.with(message.id));
            let reason = small("Could not send").tone(Tone::Bad);
            Some(row((warning, reason, retry)).gap(Space::Small))
        }
    }
}

/// The clip a message holds: a picture of it, its title and a click to play it.
fn clip_card(clip: ChatClip) -> View {
    let words = column((
        label(clip.title),
        small(clip.game).muted(),
        small("Click to open in player").muted(),
    ))
    .gap(4.0);
    let face = row((clip_preview(clip.length), words.grow()))
        .gap(Space::Medium)
        .when(narrow(460.0), Roomed::down)
        .pad(Space::Small)
        .corners(Corners::Card)
        .fill(Color::GROUND)
        .edge(1.0, Color::Line);
    pressable(format!("Play {}", clip.title), face)
        .when(Hover, |look| look.edge(1.0, Tone::Accent))
        .on_click(Chat::play_clip.with(clip.title))
}

/// A drawing in place of a frame of the clip, with a play sign and the clip's length.
fn clip_preview(length: &str) -> View {
    let frame = drawing(
        Drawing::new(144.0, 80.0)
            .rect([0.0, 0.0], [144.0, 80.0], 6.0, Color::Rgba(26, 36, 54, 255))
            .rect([12.0, 48.0], [72.0, 8.0], 4.0, Color::Tone(Tone::Accent).faded(0.75))
            .rect([12.0, 62.0], [44.0, 6.0], 3.0, Color::Rgba(255, 255, 255, 110))
            .circle([72.0, 34.0], 14.0, Color::Rgba(0, 0, 0, 140)),
    )
    .width(144.0)
    .height(80.0);
    stack((
        frame,
        icon(Icon::PLAY).size(14.0).ink(Color::ON_PICTURE).at(0.5, 0.42),
        chip(length).at(1.0, 1.0).shift(-6.0, -6.0),
    ))
    .width(144.0)
    .height(80.0)
    .corners(Corners::Control)
    .cuts()
}

#[cfg(test)]
mod tests {
    use backspin::contract::place::Place;
    use backspin::contract::view::{On, Value};
    use backspin::test::TestApp;

    use crate::Workbench;

    #[test]
    fn chat_mentions_retry_clip_and_send() {
        let mut app = TestApp::<Workbench>::new();
        let mut page = app.page("chat");
        assert!(page.sees("Yesterday"));
        assert!(page.sees("Today"));
        assert!(page.sees("Sending..."));
        assert!(page.sees("Could not send"));
        page.shot("chat");
        page.sized(380.0, 760.0).shot("chat-narrow");

        page.sized(1100.0, 760.0);
        page.click("@Mira");
        assert!(page.sees("Showing profile for @Mira"));

        page.click("Play Mirage B Hold — 4K");
        assert!(page.sees("Playing embedded clip: Mirage B Hold — 4K"));

        page.click("Try again");
        assert!(!page.sees("Could not send"));

        page.types("Nice ace!");
        page.change(On::Submit, Value::Text("Nice ace!".into()));
        assert!(page.sees("Nice ace!"));
    }

    #[test]
    fn a_draft_is_still_there_when_the_user_comes_back_to_the_page() {
        let mut app = TestApp::<Workbench>::new();
        app.page("chat").types("Who has the clutch?");
        app.leaves(&Place::Page);
        app.page("chat").click("Send");
        assert!(app.page("chat").sees("Who has the clutch?"));
    }
}

//! A squad chat with a clip in a message, a name to click and a message that failed.
//! Shows `field`, a `piece` of text that is clicked, `pressable` and a `scroll` that follows.

use backspin::prelude::*;

use crate::Workbench;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    Sending,
    Failed,
}

#[derive(Clone, Debug)]
pub struct ChatMessage {
    pub id: u32,
    pub day: &'static str,
    pub author: &'static str,
    pub time: &'static str,
    pub body: String,
    pub mention: Option<&'static str>,
    pub clip: Option<(&'static str, &'static str, &'static str)>,
    pub delivery: Delivery,
}

pub fn initial_messages() -> Vec<ChatMessage> {
    vec![
        ChatMessage {
            id: 1,
            day: "Yesterday",
            author: "Mira",
            time: "21:14",
            body: "Check out the hold on B site before we queue again.".into(),
            mention: Some("@Tobi"),
            clip: Some(("Mirage B Hold — 4K", "0:28", "Tactical Arena")),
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

impl Workbench {
    pub fn chat_page(&self) -> View {
        let messages = self.chat_messages.get();
        let active_mention = self.chat_mention.get();
        let opened_clip = self.chat_opened_clip.get();

        let banner_row = active_mention.map(|who| {
            row((
                icon(Icon::USERS).size(14.0).ink(Tone::Accent),
                small(format!("Showing profile for {who}")).grow(),
                button("Clear").quiet().on_click(Self::chat_clear_mention),
            ))
            .gap(Space::Small)
            .pad(Pads::of(12.0, 6.0))
            .corners(Corners::Control)
            .fill(Color::Tone(Tone::Accent).faded(0.12))
        });

        let clip_note = opened_clip.map(|name| {
            row((
                icon(Icon::PLAY).size(14.0).ink(Tone::Good),
                small(format!("Playing embedded clip: {name}")).grow(),
            ))
            .gap(Space::Small)
            .pad(Pads::of(12.0, 6.0))
            .corners(Corners::Control)
            .fill(Color::Tone(Tone::Good).faded(0.12))
        });

        let mut feed_items: Vec<View> = Vec::new();
        let mut last_day = "";
        for msg in &messages {
            if msg.day != last_day {
                last_day = msg.day;
                feed_items.push(day_divider(msg.day));
            }
            feed_items.push(self.chat_row(msg));
        }

        let composer = row((
            field(&self.chat_draft)
                .placeholder("Message #squad-clips (Enter to send)")
                .on_submit(Self::chat_send)
                .grow(),
            button("Send").primary().icon(Icon::ARROW_RIGHT).on_click(Self::chat_send_btn),
        ))
        .gap(Space::Small)
        .pad(Space::Medium)
        .fill(Color::Surface)
        .edge(Sides::top(1.0), Color::Line);

        column((
            row((
                column((
                    title("Squad Clip Chat"),
                    small("Share highlights, mention teammates and jump straight into clips.")
                        .muted(),
                ))
                .gap(2.0)
                .grow(),
                chip(format!("{} messages", messages.len())),
            ))
            .pad(Space::Medium)
            .edge(Sides::bottom(1.0), Color::Line),
            banner_row.map(|own| column(own).pad(Pads::of(16.0, 8.0))),
            clip_note.map(|own| column(own).pad(Pads::of(16.0, 4.0))),
            scroll(column(feed_items).gap(Space::Medium).pad(Space::Medium))
                .scrolls(Scrolls::down().following()),
            composer,
        ))
        .gap(0.0)
    }

    fn chat_row(&self, msg: &ChatMessage) -> View {
        let is_sending = msg.delivery == Delivery::Sending;
        let is_failed = msg.delivery == Delivery::Failed;
        let face = if msg.author == "You" {
            kit::avatar(msg.author, None)
        } else {
            kit::presence(msg.author, None, Tone::Good)
        };

        let status = Self::chat_status(msg);
        let body = Self::chat_body(msg);
        let clip_box = msg.clip.map(|(name, len, game)| Self::chat_clip(name, len, game));

        let bubble = column((
            row((label(msg.author), small(msg.time).muted())).gap(Space::Small),
            body,
            clip_box,
            status,
        ))
        .gap(6.0)
        .pad(Space::Medium)
        .corners(Corners::Card)
        .fill(Color::Surface)
        .edge(1.0, Color::Line)
        .when(is_sending, |own| own.opacity(0.68))
        .when(is_failed, |own| {
            own.edge(1.0, Tone::Bad).fill([Color::Surface, Color::Tone(Tone::Bad).faded(0.08)])
        })
        .grow();

        row((face, bubble)).gap(Space::Medium).align(Align::Start).key(msg.id)
    }

    /// What a message of one's own says while it is on its way, and after it failed.
    fn chat_status(msg: &ChatMessage) -> Option<View> {
        match msg.delivery {
            Delivery::Sent => None,
            Delivery::Sending => Some(
                row((
                    icon(Icon::CIRCLE_NOTCH).size(12.0).ink(Color::Muted),
                    small("Sending...").muted(),
                ))
                .gap(4.0),
            ),
            Delivery::Failed => Some(
                row((
                    icon(Icon::WARNING_CIRCLE).size(14.0).ink(Tone::Bad),
                    small("Could not send").tone(Tone::Bad),
                    button("Try again").quiet().on_click(Self::chat_retry.with(msg.id)),
                ))
                .gap(Space::Small),
            ),
        }
    }

    fn chat_body(msg: &ChatMessage) -> View {
        let Some(who) = msg.mention else { return text(msg.body.clone()) };
        let mention = piece(who)
            .strong()
            .ink(Tone::Accent)
            .fill(Color::Tone(Tone::Accent).faded(0.16))
            .on_click(Self::chat_pick_mention.with(who));
        text((mention, " ", msg.body.clone()))
    }

    /// The clip a message holds: a picture of it, its name and a click to play it.
    fn chat_clip(name: &'static str, len: &'static str, game: &'static str) -> View {
        let words =
            column((label(name), small(game).muted(), small("Click to open in player").muted()))
                .gap(4.0)
                .grow();
        pressable(
            format!("Play {name}"),
            row((clip_preview(len), words))
                .gap(Space::Medium)
                .when(narrow(460.0), Roomed::down)
                .pad(Space::Small)
                .corners(Corners::Card)
                .fill(Color::GROUND)
                .edge(1.0, Color::Line),
        )
        .when(Hover, |own| own.edge(1.0, Tone::Accent))
        .on_click(Self::chat_open_clip.with(name))
    }

    fn chat_pick_mention(&self, who: &'static str) {
        self.chat_mention.set(Some(who.to_owned()));
    }

    fn chat_clear_mention(&self) {
        self.chat_mention.set(None);
    }

    fn chat_open_clip(&self, name: &'static str) {
        self.chat_opened_clip.set(Some(name.to_owned()));
    }

    fn chat_retry(&self, id: u32) {
        self.chat_messages.update(|all| {
            if let Some(msg) = all.iter_mut().find(|own| own.id == id) {
                msg.delivery = Delivery::Sent;
            }
        });
    }

    fn chat_send_btn(&self) {
        let draft = self.chat_draft.get();
        self.chat_send(draft);
    }

    fn chat_send(&self, draft: String) {
        let body = draft.trim().to_owned();
        if body.is_empty() {
            return;
        }
        self.chat_messages.update(|all| {
            let next_id = all.iter().map(|own| own.id).max().unwrap_or(0) + 1;
            all.push(ChatMessage {
                id: next_id,
                day: "Today",
                author: "You",
                time: "19:45",
                body,
                mention: None,
                clip: None,
                delivery: Delivery::Sent,
            });
        });
        self.chat_draft.set(String::new());
    }
}

/// A picture drawn in place of a frame of the clip, with a play sign and its length.
fn clip_preview(len: &str) -> View {
    let thumb = drawing(
        Drawing::new(144.0, 80.0)
            .rect([0.0, 0.0], [144.0, 80.0], 6.0, Color::Rgba(26, 36, 54, 255))
            .rect([12.0, 48.0], [72.0, 8.0], 4.0, Color::Tone(Tone::Accent).faded(0.75))
            .rect([12.0, 62.0], [44.0, 6.0], 3.0, Color::Rgba(255, 255, 255, 110))
            .circle([72.0, 34.0], 14.0, Color::Rgba(0, 0, 0, 140)),
    )
    .width(144.0)
    .height(80.0);
    stack((
        thumb,
        icon(Icon::PLAY).size(14.0).ink(Color::ON_PICTURE).at(0.5, 0.42),
        chip(len).at(1.0, 1.0).shift(-6.0, -6.0),
    ))
    .width(144.0)
    .height(80.0)
    .corners(Corners::Control)
    .cuts()
}

fn day_divider(day: &str) -> View {
    row((divider().grow(), small(day).muted(), divider().grow()))
        .gap(Space::Medium)
        .align(Align::Center)
}

#[cfg(test)]
mod tests {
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
}

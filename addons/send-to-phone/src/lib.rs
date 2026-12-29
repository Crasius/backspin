//! Hands a clip to your phone: scan a code, and the video goes straight from this PC to it.

use backspin::prelude::*;

#[derive(Default)]
struct SendToPhone;

#[derive(Settings)]
struct Prefs {
    /// Quality
    #[setting(default = Quality::Full)]
    quality: Quality,
}

#[derive(Choices, Clone, Copy, PartialEq)]
enum Quality {
    /// 1080p
    Full,
    /// 720p, faster to send
    Small,
}

impl Addon for SendToPhone {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.clip_menu("Send to phone", Self::open).icon(Icon::BROADCAST).needs_video();
        app.may(Permission::HomeNetwork, "to hand the clip to your phone while its code is open");
    }
}

impl SendToPhone {
    fn open(&self, clip: Clip) {
        sheet::open(
            "Send to phone",
            Phone { clip, step: State::default(), made: State::default() },
        );
    }
}

/// The sheet with the code. Closing it ends whatever still runs, the offer too.
struct Phone {
    clip: Clip,
    step: State<Step>,
    /// How much of the copy is made, 0 to 1.
    made: State<f32>,
}

#[derive(Clone, Default)]
enum Step {
    #[default]
    Copying,
    /// The phone can fetch the video here.
    Offered(String),
    Fetched,
}

impl Sheet for Phone {
    fn view(&self) -> View {
        let step = match self.step.get() {
            Step::Copying => column((
                text("Making a copy your phone can play"),
                progress(self.made.get()).width(240.0),
            )),
            Step::Offered(address) => column((
                qr(address).size(240.0),
                text("Scan this with your phone's camera."),
                small("Your phone has to be in the same network as this PC.").muted(),
            )),
            Step::Fetched => column((
                icon(Icon::CHECK_CIRCLE).size(48.0).tone(Tone::Good),
                text("The video is on your phone."),
                button("Close").primary().on_click(Self::close),
            )),
        };
        step.align(Align::Center).gap(Space::Large).pad(Space::Large)
    }

    async fn run(&self) -> Result {
        // Phones play neither a clip's AV1 nor its second track of sound.
        let lines = match settings::<Prefs>().quality {
            Quality::Full => 1080,
            Quality::Small => 720,
        };
        let copy = media::portable(&self.clip).max_height(lines).progress(&self.made).await?;
        let mut offer = files::offer(copy, &self.clip.title).await?;
        self.step.set(Step::Offered(offer.url().to_owned()));
        offer.fetched().await?;
        self.step.set(Step::Fetched);
        Ok(())
    }
}

impl Phone {
    fn close(&self) {
        sheet::close();
    }
}

backspin::export!(SendToPhone);

#[cfg(test)]
mod tests {
    use backspin::contract::op::{MediaOp, Op};
    use backspin::contract::view::Kind;
    use backspin::test::{TestApp, clip};

    use super::*;

    fn is_offer(op: &Op) -> bool {
        matches!(op, Op::Offer { .. })
    }

    #[test]
    fn the_phone_scans_a_code_and_fetches_the_video_once() {
        let mut app = TestApp::<SendToPhone>::new();
        let own = app.clip(clip("cs2"));

        app.pick("Send to phone", [own]);

        let shown = app.sheet();
        let code = &shown.tree().children[0].kind;
        assert_eq!(*code, Kind::Qr("http://192.168.0.2:8080/clip".into()));

        app.ends(is_offer);
        let mut shown = app.sheet();
        assert!(shown.sees("The video is on your phone."));
        shown.click("Close");
        assert!(!app.holds(|op| matches!(op, Op::Sheet { .. })));
    }

    #[test]
    fn closing_the_sheet_ends_the_offer() {
        let mut app = TestApp::<SendToPhone>::new();
        let own = app.clip(clip("cs2"));
        app.pick("Send to phone", [own]);
        assert!(app.holds(is_offer));
        app.close_sheet();
        assert!(!app.holds(is_offer));
    }

    #[test]
    fn a_copy_that_cannot_be_made_offers_nothing() {
        let mut app = TestApp::<SendToPhone>::new();
        app.settings(&Prefs { quality: Quality::Small });
        let is_copy = |op: &Op| matches!(op, Op::Media(MediaOp::Portable { max_height: 720, .. }));
        app.refuses(is_copy, FaultKind::Busy, "No encoder is free");
        let own = app.clip(clip("cs2"));
        app.pick("Send to phone", [own]);
        assert_eq!(app.failed(), ["No encoder is free"]);
        assert!(!app.holds(|op| is_offer(op) || matches!(op, Op::Sheet { .. })));
    }
}

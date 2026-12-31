//! Everything an add-on can have made of clips, each in its shortest form: several clips behind a
//! title as one video, a copy with other sound, and a copy for a phone.
//!
//! `crates/bsp-host/tests/makers.rs` runs it in the real host and looks at the files.

use backspin::prelude::*;

#[derive(Default)]
pub struct Films;

impl Addon for Films {
    fn setup(app: &mut Setup<Self>) {
        app.group_menu(t!("join"), Self::join).group(group::MAKE).needs_video();
        app.clip_menu(t!("quiet"), Self::quiet).needs_track(Track::Microphone).needs_video();
        app.clip_menu(t!("phone"), Self::phone).group(group::SHARE).needs_video();
        app.works_in_background();
        app.may(Permission::MakeClips, t!("may.make_clips"));
        app.may(Permission::Sound, t!("may.sound"));
        app.may(Permission::HomeNetwork, t!("may.home_network"));
    }
}

/// How long the title stands.
const TITLE_TIME: Span = millis(2_500);
/// What is shown around a moment.
const AROUND_MOMENT: Span = secs(2);

impl Films {
    /// The clips as they were played, each from two seconds before its first moment to two after
    /// its last, behind a title.
    async fn join(&self, mut clips: Vec<Clip>) -> Result {
        clips.sort_by_key(|clip| clip.created);
        let first = clips.first().context(t!("nothing"))?;
        let job = jobs::start(t!("join"));
        let title = stack((picture(first.picture_at(Span(0))), card(display(t!("title")))));
        media::draw("title", (1920, 1080), title.align(Align::Center)).await?;
        let mut film = media::compose(t!("title")).game(&first.game);
        film = film.cover(media::kept("title"), TITLE_TIME);
        for clip in &clips {
            let (start, end) = played_part(clip);
            film = film.part(clip.id, start, end);
        }
        let film_clip = film.progress(&job).make().await?;
        app::tell_and_open(t!("ready"), Target::Clip { clip: film_clip, at: None });
        Ok(())
    }

    /// A copy whose microphone has a tenth of its loudness.
    async fn quiet(&self, clip: Clip) -> Result {
        let copy = media::sound(&clip, Track::Microphone)
            .through(|block| block.iter_mut().for_each(|sample| *sample *= 0.1))
            .into_copy(&clip.title)
            .await?;
        app::tell_and_open(t!("ready"), Target::Clip { clip: copy, at: None });
        Ok(())
    }

    /// Offers a copy every phone plays, once, to whoever scans the code.
    async fn phone(&self, clip: Clip) -> Result {
        let copy = media::portable(&clip).max_height(720).await?;
        let mut offer = files::offer(copy, &clip.title).await?;
        app::tell(offer.url());
        offer.fetched().await?;
        Ok(())
    }
}

/// From shortly before the clip's first moment to shortly after its last; all of a clip without one.
fn played_part(clip: &Clip) -> (Span, Span) {
    let moments = || clip.moments.iter().map(|moment| moment.at);
    let start = moments().min().map_or(Span(0), |first| (first - AROUND_MOMENT).max(Span(0)));
    let end = moments().max().map_or(clip.length, |last| (last + AROUND_MOMENT).min(clip.length));
    (start, end)
}

backspin::export!(Films);

//! The films of an export (`crate::export::films`) while a pass runs: each one's decoder beside the clip's, and
//! its picture in its place between what add-ons drew.
//!
//! - **The same thread and device** as the clip's pictures, so the card keeps the order: a film's picture is
//!   drawn into its place in the composer's memory before the frame it shows on is made. What reads its
//!   file is beside them, as for the clip (`super::beside`).
//! - **Only what is new.** A picture that shows on several frames is decoded and drawn once.
//! - **Opened with the clip's decoder**, before anything is read, so a film the card does not decode says so
//!   at once. Every pass starts a video again from its keyframe.
//! - Whatever fails here names the film ([`ExportError::Film`]).

use std::thread::Scope;

use bsp_decode::{Decoder, Room};
use bsp_gpu::{Composer, FilmPicture, GpuDevice, PictureLease, Still};

use super::beside::Samples;
use super::card::Card;
use super::{on_card, opened};
use crate::export::ExportError;
use crate::export::control::Turn;
use crate::export::source::Clip;
use crate::export::source::films::{Film, Source};

/// What a film has on the card as long as its pipeline is open.
pub(crate) enum OnCard {
    Still(Still),
    Video(Box<Decoder>),
}

impl OnCard {
    /// One for each of `films`, in their order.
    pub(crate) fn all(films: &[Film], card: &Card) -> Result<Vec<Self>, ExportError> {
        let open = |film: &Film| {
            let device = card.device();
            let made = match &film.source {
                Source::Still { size, pixels } => {
                    Still::new(device, *size, pixels).map(Self::Still).map_err(ExportError::from)
                }
                Source::Video(clip) => {
                    // One picture at a time: it is drawn into its place and not looked at again.
                    let room = Room { held: 1, is_reordered: clip.track.is_reordered() };
                    opened(Decoder::on(device, &clip.spec.config, room))
                        .map(|decoder| Self::Video(Box::new(decoder)))
                }
            };
            made.map_err(|error| error.of_film(film.id))
        };
        films.iter().map(open).collect()
    }
}

/// The films of one pass.
pub(crate) struct Films<'a>(Vec<Playing<'a>>);

struct Playing<'a> {
    film: &'a Film,
    on: &'a mut OnCard,
    /// The samples of a video from its keyframe on, and the number of the next.
    samples: Option<(Samples, usize)>,
    in_place: InPlace,
}

/// What the composer has in a film's place.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InPlace {
    /// Whatever the pass before left there.
    Unknown,
    Nothing,
    Picture(usize),
}

impl<'a> Films<'a> {
    /// Starts all films of `laid`, with what they have on the card, from their beginning; `again` when their
    /// decoders ran before. Their files are read on threads of `files`.
    pub(crate) fn start<'scope>(
        laid: (&'scope [Film], &'a mut [OnCard]),
        again: bool,
        (files, turn): (&'scope Scope<'scope, '_>, &Turn<'_>),
    ) -> Result<Self, ExportError>
    where
        'scope: 'a,
    {
        let start = |(film, on): (&'scope Film, &'a mut OnCard)| {
            let samples = match (&mut *on, &film.source) {
                (OnCard::Video(decoder), Source::Video(clip)) => {
                    if again {
                        decoder.flush();
                    }
                    decoder.prime()?;
                    Some((Samples::of(clip, files, turn)?, clip.key))
                }
                _ => None,
            };
            Ok(Playing { film, on, samples, in_place: InPlace::Unknown })
        };
        let named = |(film, on): (&'scope Film, &'a mut OnCard)| {
            start((film, on)).map_err(|error: ExportError| error.of_film(film.id))
        };
        laid.0.iter().zip(laid.1).map(named).collect::<Result<_, _>>().map(Self)
    }

    /// Puts what the films show on frame `frame` of the new video on the pictures `composer` makes from
    /// here on.
    pub(crate) fn show(
        &mut self,
        frame: usize,
        (device, turn): (&GpuDevice, &Turn<'_>),
        composer: &mut Composer,
    ) -> Result<(), ExportError> {
        for own in &mut self.0 {
            let picture = own.film.pictures.get(frame).copied().flatten();
            let wanted = picture.map_or(InPlace::Nothing, InPlace::Picture);
            if own.in_place != wanted {
                let put = own.put(picture, (device, turn), composer);
                put.map_err(|error| error.of_film(own.film.id))?;
                own.in_place = wanted;
            }
        }
        Ok(())
    }
}

impl Playing<'_> {
    /// Puts picture `picture` in the film's place, or clears it.
    fn put(
        &mut self,
        picture: Option<usize>,
        (device, turn): (&GpuDevice, &Turn<'_>),
        composer: &mut Composer,
    ) -> Result<(), ExportError> {
        let Film { place, stands, source, .. } = self.film;
        let Some(picture) = picture else {
            return Ok(composer.set_film(device, *place, None)?);
        };
        let lease;
        let shown = match (&mut *self.on, source, &mut self.samples) {
            (OnCard::Still(still), ..) => FilmPicture::Still(still),
            (OnCard::Video(decoder), Source::Video(clip), Some(samples)) => {
                lease = decode_to(picture, decoder, (clip, samples), turn)?;
                FilmPicture::Video(&lease, clip.colour())
            }
            // Its decoder and its samples come from its source.
            (OnCard::Video(_), ..) => return Ok(()),
        };
        Ok(composer.set_film(device, *place, Some((shown, stands)))?)
    }
}

/// Decodes up to picture `wanted`, which lies no earlier than the next one.
fn decode_to(
    wanted: usize,
    decoder: &mut Decoder,
    (clip, (samples, next)): (&Clip, &mut (Samples, usize)),
    turn: &Turn<'_>,
) -> Result<PictureLease, ExportError> {
    let mut shown = None;
    for number in *next..=wanted {
        let data = samples.next()?;
        // After the wait: nothing more goes to the card once the try is over.
        turn.check()?;
        shown = decoder.send(&data, number == wanted)?;
        samples.give_back(data);
    }
    *next = wanted + 1;
    let count = |to: usize| to.saturating_sub(clip.key) as u64;
    let missing = ExportError::Frames { decoded: count(wanted), wanted: count(wanted) + 1 };
    on_card(shown.ok_or(missing)?)
}

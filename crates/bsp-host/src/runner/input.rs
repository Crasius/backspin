//! The recorded input of clips, for an add-on that draws it. The files of the last clips stay open:
//! a layer asks for the next frames of the same one ([`INPUTS`]). The made-up clip's
//! ([`ClipId::SAMPLE`]) is in memory.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::sync::{Mutex, PoisonError};

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::input::{About, Input};
use bsp_input::demo;
use bsp_input::shared::Recorded;
use bsp_store::library::input::input_path;

use crate::library::Library;

/// Clips whose input stays open for an add-on: the one that plays, and the one before it.
const INPUTS: usize = 2;

type Open = Recorded<Box<dyn Track>>;

trait Track: Read + Seek + Send {}
impl<T: Read + Seek + Send> Track for T {}

/// The input an add-on asked for last (module doc).
#[derive(Default)]
pub(crate) struct Inputs(Mutex<VecDeque<(ClipId, Open)>>);

impl Inputs {
    pub(crate) fn about(&self, library: &Library, clip: ClipId) -> Option<About> {
        self.read(library, clip, |own| Some(own.about().clone()))
    }

    pub(crate) fn between(
        &self,
        library: &Library,
        clip: ClipId,
        (from, to): (Span, Span),
    ) -> Option<Input> {
        self.read(library, clip, |own| own.between(from, to).ok())
    }

    fn read<T>(
        &self,
        library: &Library,
        clip: ClipId,
        read: impl FnOnce(&mut Open) -> Option<T>,
    ) -> Option<T> {
        let mut inputs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = inputs.iter().position(|(own, _)| *own == clip);
        let mut input = if let Some((_, input)) = at.and_then(|at| inputs.remove(at)) {
            input
        } else {
            let track: Box<dyn Track> = if clip == ClipId::SAMPLE {
                Box::new(Cursor::new(demo::file()?))
            } else {
                let held = library.get(clip).filter(|held| held.has_input)?;
                // Most clips have none.
                Box::new(BufReader::new(File::open(input_path(&held.video)).ok()?))
            };
            Recorded::new(track).ok()?
        };
        let said = read(&mut input);
        inputs.truncate(INPUTS - 1);
        inputs.push_front((clip, input));
        said
    }

    /// Closes the files.
    pub(crate) fn forget(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

//! The clip sound through `PlaySoundW` ([`crate::sound`]).

use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::core::PCWSTR;

/// Starts playing a WAV file held in memory and returns at once; false when it did not start.
/// The buffer is `'static` because the playback reads it after the call returns.
pub(crate) fn play_wav_async(wav: &'static [u8]) -> bool {
    // SAFETY: with SND_MEMORY the first argument points at a complete WAV image, not a string;
    // it lives for the whole process, so the asynchronous playback never outlives it.
    let played = unsafe {
        PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT)
    };
    played.as_bool()
}

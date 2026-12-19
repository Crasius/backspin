//! The `AudioSpecificConfig` inside an `mp4a` sample entry's `esds` (ISO/IEC 14496-14, 5.6;
//! the descriptors of ISO/IEC 14496-1, 7.2.6).

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::boxes::{Reader, children};
use crate::error::{MediaError, Result};

/// The `AudioSpecificConfig` bytes of an `mp4a` entry body.
pub(crate) fn audio_specific_config(mp4a: &[u8]) -> Result<&[u8]> {
    let mut r = Reader::new(mp4a);
    r.skip(8)?; // reserved, data_reference_index
    let version = r.u16()?; // QuickTime sound description version, 0 in ISO files
    r.skip(18)?; // revision, vendor, channels, sample size, pre_defined, reserved, sample rate
    match version {
        0 => {}
        1 => r.skip(16)?,
        2 => r.skip(36)?,
        _ => return Err(MediaError::Unsupported("mp4a version")),
    }
    let esds = children(r.rest())
        .filter_map(Result::ok)
        .find(|(kind, _)| kind == b"esds")
        .ok_or(MediaError::Malformed("mp4a without esds"))?;
    let mut r = Reader::new(esds.1);
    r.full_header()?;
    let es = descriptor(&mut r, 0x03)?;
    let mut es = Reader::new(es);
    es.u16()?; // ES_ID
    let flags = es.u8()?;
    if flags & 0x80 != 0 {
        es.u16()?; // dependsOn_ES_ID
    }
    if flags & 0x40 != 0 {
        let len = es.u8()?;
        es.skip(usize::from(len))?; // URL
    }
    if flags & 0x20 != 0 {
        es.u16()?; // OCR_ES_Id
    }
    let config = descriptor(&mut es, 0x04)?;
    let mut config = Reader::new(config);
    if config.u8()? != 0x40 {
        return Err(MediaError::Unsupported("audio other than MPEG-4 AAC"));
    }
    config.skip(12)?; // stream type, buffer size, bitrates
    descriptor(&mut config, 0x05)
}

/// The body of the next descriptor, which must carry `tag`.
fn descriptor<'a>(r: &mut Reader<'a>, tag: u8) -> Result<&'a [u8]> {
    if r.u8()? != tag {
        return Err(MediaError::Malformed("esds descriptor tag"));
    }
    let mut len: usize = 0;
    for _ in 0..4 {
        let byte = r.u8()?;
        len = (len << 7) | usize::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            return r.bytes(len);
        }
    }
    Err(MediaError::Malformed("esds descriptor length"))
}

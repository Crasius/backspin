//! Sample entries of `stsd`: the video entry of the track's codec with its configuration box and
//! `colr` (`av01` with `av1C`: the AV1 binding, 2.2 and 2.3; `hvc1` with `hvcC` and `avc1` with
//! `avcC`: ISO/IEC 14496-15, 8.4.1 and 5.4.2, the entries whose parameter sets live in the
//! record only), and `mp4a` with `esds` (ISO/IEC 14496-14, 5.6; the descriptors of ISO/IEC
//! 14496-1, 7.2.6).

use bsp_model::clip::VideoCodec;

use crate::boxes::BoxBuf;
use crate::error::{MediaError, Result};
use crate::track::{AudioSpec, VideoSpec};

/// The four-character codes of a codec's sample entry and of its configuration box.
pub(crate) const fn entry_codes(codec: VideoCodec) -> ([u8; 4], [u8; 4]) {
    match codec {
        VideoCodec::Av1 => (*b"av01", *b"av1C"),
        VideoCodec::Hevc => (*b"hvc1", *b"hvcC"),
        VideoCodec::H264 => (*b"avc1", *b"avcC"),
    }
}

/// The compressor name as a Pascal string, padded to 32 bytes by the writer: the names the
/// AV1 binding and ISO/IEC 14496-15 recommend.
const fn compressor(codec: VideoCodec) -> &'static [u8] {
    match codec {
        VideoCodec::Av1 => b"\x0aAOM Coding",
        VideoCodec::Hevc => b"\x0bHEVC Coding",
        VideoCodec::H264 => b"\x0aAVC Coding",
    }
}

pub(crate) fn write_video(out: &mut BoxBuf, video: &VideoSpec) -> Result<()> {
    let codec = video.config.codec();
    let (entry_code, record_code) = entry_codes(codec);
    let name = compressor(codec);
    let entry = out.open(entry_code);
    out.zeros(6); // reserved
    out.u16(1); // data_reference_index
    out.zeros(16); // pre_defined, reserved, pre_defined[3]
    out.u16(dimension(video.width)?);
    out.u16(dimension(video.height)?);
    out.u32(0x0048_0000); // 72 dpi horizontal
    out.u32(0x0048_0000); // 72 dpi vertical
    out.u32(0); // reserved
    out.u16(1); // frame_count
    out.bytes(name);
    out.zeros(32 - name.len());
    out.u16(0x0018); // depth: colour, no alpha
    out.u16(0xFFFF); // pre_defined = -1
    let record = out.open(record_code);
    out.bytes(video.config.record());
    out.close(record)?;
    let info = video.config.info();
    if let Some(color) = info.color {
        let colr = out.open(*b"colr");
        out.bytes(b"nclx");
        out.u16(color.primaries.into());
        out.u16(color.transfer.into());
        out.u16(color.matrix.into());
        out.u8(if info.full_range { 0x80 } else { 0 });
        out.close(colr)?;
    }
    out.close(entry)
}

fn dimension(value: u32) -> Result<u16> {
    u16::try_from(value).map_err(|_| MediaError::InvalidInput("video size above 65535"))
}

pub(crate) fn write_mp4a(out: &mut BoxBuf, audio: &AudioSpec) -> Result<()> {
    let entry = out.open(*b"mp4a");
    out.zeros(6); // reserved
    out.u16(1); // data_reference_index
    out.zeros(8); // reserved
    out.u16(audio.channels().into());
    out.u16(16); // samplesize
    out.u32(0); // pre_defined, reserved
    let rate = u16::try_from(audio.sample_rate())
        .map_err(|_| MediaError::Unsupported("audio sample rate above 65535 Hz"))?;
    out.u32(u32::from(rate) << 16); // 16.16 fixed point
    write_esds(out, &audio.asc)?;
    out.close(entry)
}

fn write_esds(out: &mut BoxBuf, asc: &[u8]) -> Result<()> {
    // DecoderSpecificInfo (tag 5) holds the AudioSpecificConfig.
    let dsi_len = descriptor_len(asc.len())?;
    // DecoderConfigDescriptor (tag 4): 13 fixed bytes plus the DecoderSpecificInfo.
    let dcd_body = 13 + 1 + dsi_len.len() + asc.len();
    let dcd_len = descriptor_len(dcd_body)?;
    // ES_Descriptor (tag 3): 3 fixed bytes, the DecoderConfigDescriptor, SLConfigDescriptor.
    let es_body = 3 + 1 + dcd_len.len() + dcd_body + 3;
    let es_len = descriptor_len(es_body)?;

    let esds = out.open_full(*b"esds", 0, 0);
    out.u8(0x03);
    out.bytes(&es_len);
    out.u16(0); // ES_ID
    out.u8(0); // no stream dependence, URL or OCR stream
    out.u8(0x04);
    out.bytes(&dcd_len);
    out.u8(0x40); // objectTypeIndication: Audio ISO/IEC 14496-3
    out.u8(0x15); // streamType audio (5) << 2, upStream 0, reserved 1
    out.u24(0); // bufferSizeDB
    out.u32(0); // maxBitrate
    out.u32(0); // avgBitrate: variable
    out.u8(0x05);
    out.bytes(&dsi_len);
    out.bytes(asc);
    out.u8(0x06); // SLConfigDescriptor
    out.u8(1);
    out.u8(0x02); // predefined: MP4
    out.close(esds)
}

/// The descriptor length field: 7 bits per byte, most significant first, high bit = more.
fn descriptor_len(len: usize) -> Result<Vec<u8>> {
    if len >= 1 << 28 {
        return Err(MediaError::TooLarge("esds descriptor"));
    }
    let mut out = Vec::with_capacity(4);
    for shift in [21, 14, 7] {
        if len >> shift > 0 {
            out.push(u8::try_from((len >> shift) & 0x7F).unwrap_or(0) | 0x80);
        }
    }
    out.push(u8::try_from(len & 0x7F).unwrap_or(0));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_lengths_use_the_shortest_expandable_form() {
        assert_eq!(descriptor_len(2).unwrap(), [2]);
        assert_eq!(descriptor_len(127).unwrap(), [127]);
        assert_eq!(descriptor_len(128).unwrap(), [0x81, 0x00]);
        assert_eq!(descriptor_len(300).unwrap(), [0x82, 0x2C]);
        assert!(descriptor_len(1 << 28).is_err());
    }
}

//! One frame of a clip as a picture file ([`run`]): what a cover shows of a moment. It is decoded
//! on the graphics card, as every frame, and written as a plain bitmap, which loses nothing and
//! costs no time; the file lives as long as the work it is for.

use std::fs;

use bsp_decode::Gpu;
use bsp_decode::stills::{self, RgbaImage, StillError};
use bsp_gpu::AdapterChoice;
use bsp_model::clip::VideoInfo;
use bsp_model::media_job::{MediaMade, StillJob};
use bsp_model::settings::GpuChoice;
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;

use super::ExportError;
use super::source::Clip;

/// The bitmap's two headers, `BITMAPFILEHEADER` and `BITMAPINFOHEADER`.
const HEADERS: u32 = 14 + 40;

/// Makes the picture of `job`. `adapter` is the settings' GPU.
pub fn run(job: &StillJob, adapter: Option<&GpuChoice>) -> Result<MediaMade, ExportError> {
    let clip = Clip::open(&job.video, None)?;
    let at = job.at.max(TimeSpan::ZERO).min(clip.length());
    let gpu = Gpu::of(AdapterChoice::of_setting(adapter))?;
    let still = stills::thumbnail_on(&gpu, &job.video, at, at, job.width);
    let still = still.map_err(|error| match error {
        StillError::Media(error) => error.into(),
        StillError::Decode(error) => ExportError::Decode(error),
    })?;
    let bytes = bitmap(&still);
    fs::write(&job.destination, &bytes).map_err(ExportError::Write)?;
    let video = VideoInfo {
        codec: clip.spec.config.codec(),
        width: still.width,
        height: still.height,
        frame_rate: clip.spec.frame_rate,
        bitrate: clip.bitrate(),
        hdr: false,
    };
    let bytes = ByteSize::from_bytes(bytes.len() as u64);
    Ok(MediaMade { duration: TimeSpan::ZERO, bytes, video, tracks: Vec::new(), parts: Vec::new() })
}

/// `picture` as a BMP file of 32 bits a pixel, its rows from the top.
fn bitmap(picture: &RgbaImage) -> Vec<u8> {
    let size = u32::try_from(picture.pixels.len()).unwrap_or(0);
    let signed = |side: u32| i32::try_from(side).unwrap_or(0);
    let mut file = Vec::with_capacity(HEADERS as usize + picture.pixels.len());
    file.extend_from_slice(b"BM");
    for value in [HEADERS + size, 0, HEADERS, 40] {
        file.extend_from_slice(&value.to_le_bytes());
    }
    // A height below zero says that the first row is the upper one.
    for value in [signed(picture.width), -signed(picture.height)] {
        file.extend_from_slice(&value.to_le_bytes());
    }
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&32u16.to_le_bytes());
    for value in [0, size, 0, 0, 0, 0] {
        file.extend_from_slice(&u32::to_le_bytes(value));
    }
    for [red, green, blue, _] in picture.pixels.as_chunks::<4>().0 {
        file.extend_from_slice(&[*blue, *green, *red, 0]);
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bitmap_reads_back_as_the_same_picture() {
        let pixels: Vec<u8> = (0..6u8).flat_map(|at| [at * 40, 255 - at * 40, at, 255]).collect();
        let file = bitmap(&RgbaImage { width: 3, height: 2, pixels: pixels.clone() });
        let read = bsp_store::library::picture::decode(&file, 100).unwrap();
        assert_eq!((read.width, read.height), (3, 2));
        assert_eq!(read.pixels, pixels);
    }
}

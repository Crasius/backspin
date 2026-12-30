//! A picture's samples read back into host memory, for the tests' frame hashes (feature
//! `test-support`).

use std::sync::PoisonError;

use bsp_media::{Frame, Plane, PlaneRef};

use super::Content;

/// A frame's visible samples, one `u16` each at the frame's bit depth: luma, then the two chroma
/// planes (a quarter of the luma's samples each at 4:2:0, as many at 4:4:4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Samples {
    pub width: usize,
    pub height: usize,
    pub bit_depth: u8,
    pub luma: Vec<u16>,
    pub u: Vec<u16>,
    pub v: Vec<u16>,
}

impl Samples {
    /// The samples of a frame in system memory.
    pub fn of(frame: &Frame) -> Self {
        let wide = frame.bit_depth() > 8;
        let read = |plane: Plane| {
            frame.plane(plane).map(|plane| visible(&plane, wide)).unwrap_or_default()
        };
        Self {
            width: frame.width(),
            height: frame.height(),
            bit_depth: frame.bit_depth(),
            luma: read(Plane::Y),
            u: read(Plane::U),
            v: read(Plane::V),
        }
    }

    /// FNV-1a over every sample: luma, then U, then V.
    pub fn hash(&self) -> u64 {
        let samples = self.luma.iter().chain(&self.u).chain(&self.v);
        samples.fold(0xcbf2_9ce4_8422_2325_u64, |hash, &sample| {
            (hash ^ u64::from(sample)).wrapping_mul(0x0100_0000_01b3)
        })
    }
}

fn visible(plane: &PlaneRef<'_>, wide: bool) -> Vec<u16> {
    let mut samples = Vec::with_capacity(plane.width * plane.height);
    for row in 0..plane.height {
        let start = row * plane.stride;
        if wide {
            let bytes = &plane.data[start..start + plane.width * 2];
            samples.extend(bytes.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair)));
        } else {
            samples
                .extend(plane.data[start..start + plane.width].iter().map(|&byte| u16::from(byte)));
        }
    }
    samples
}

/// A picture's samples; one on the graphics card is copied down first, as planes in their own
/// chroma format (panics when that fails: a test helper).
pub(super) fn read(content: &Content) -> Samples {
    match content {
        Content::Host(frame) => Samples::of(&frame.lock().unwrap_or_else(PoisonError::into_inner)),
        Content::Card(lease) => {
            let picture = bsp_decode::download(lease, 0).expect("the frame copies down");
            let wide = picture.bytes() == 2;
            let words: Vec<u16> = if wide {
                let pairs = picture.data.as_chunks::<2>().0.iter();
                pairs.map(|&pair| u16::from_le_bytes(pair)).collect()
            } else {
                picture.data.iter().map(|&byte| u16::from(byte)).collect()
            };
            let (chroma_width, chroma_height) = picture.chroma_size();
            let (luma, chroma) = words.split_at(picture.width * picture.height);
            let (u, v) = chroma.split_at(chroma_width * chroma_height);
            Samples {
                width: picture.width,
                height: picture.height,
                bit_depth: picture.bit_depth,
                luma: luma.to_vec(),
                u: u.to_vec(),
                v: v.to_vec(),
            }
        }
    }
}

//! JPEG through the Windows Imaging Component (WIC), the codec Windows ships: the clips' pictures
//! (`crate::library::picture`) are encoded by the recorder and the app and decoded by the app, so
//! neither links an image codec of its own.
//!
//! - **Apartment.** WIC's factory and codecs are free-threaded \[docs: WIC, Threading\]. Each call
//!   enters the multithreaded apartment for its own work ([`Apartment`]) and leaves it after; a
//!   thread that already lives in a single-threaded apartment keeps it, and the call works there
//!   too. The process keeps the apartment from its first call on (`CoIncrementMTAUsage`, [`keep`]).
//!   Without it, the last thread that leaves takes COM down with what the call loaded, and the
//!   next call sets all of it up again: a decode of a stored picture took 3.7 to 4.9 ms that way
//!   and takes 0.3 to 0.8 ms with the apartment kept \[measured in a process with no
//!   other apartment, 200 decodes of an 816 x 459 picture to 102, 320 and 816 pixels\].
//! - **Encode.** RGBA becomes a WIC bitmap over the caller's buffer, a format converter turns it
//!   into 24-bit BGR (the JPEG encoder's native format), and the encoder writes into a growing
//!   memory stream (`SHCreateMemStream`) at the quality the caller gives (the `ImageQuality`
//!   encoder option, 0.0 to 1.0 \[docs: JPEG native codec\]); the bytes are then read back out.
//! - **Decode.** The bytes go into a memory stream, the decoder reads its first frame, a Fant
//!   scaler (box-like, made for downscaling) brings it to the width asked for, and a converter
//!   hands out 32-bit RGBA. The file may be a stranger's: what comes out has at most [`LARGEST`]
//!   pixels, and two large ones are read at a time ([`Turn`]), the others wait.

use std::ffi::c_void;
use std::io;
use std::mem::ManuallyDrop;
use std::sync::{Condvar, Mutex, Once, PoisonError};

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppRGBA, IWICBitmapFrameDecode, IWICBitmapFrameEncode, IWICBitmapSource,
    IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoIncrementMTAUsage,
    CoInitializeEx, CoUninitialize, IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_R4};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{Interface, PWSTR};

use super::to_io;

/// The most pixels of a decoded picture: 4096 by 4096, 64 MB.
const LARGEST: u64 = 1 << 24;
/// From here on a picture waits for its turn (ours): every picture of our own is far smaller.
const LARGE: u64 = 1 << 22;
/// Large pictures read at a time (ours).
const TURNS: usize = 2;

/// The large pictures that are read right now.
static READING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

/// The right to read a large picture.
struct Turn;

impl Turn {
    fn wait() -> Self {
        let (reading, ended) = &READING;
        let reading = reading.lock().unwrap_or_else(PoisonError::into_inner);
        let free = ended.wait_while(reading, |own| *own >= TURNS);
        *free.unwrap_or_else(PoisonError::into_inner) += 1;
        Self
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let (reading, ended) = &READING;
        *reading.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        ended.notify_one();
    }
}

/// Decoded pixels: 8-bit RGBA, rows top to bottom without padding.
pub(crate) struct Rgba {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
}

/// Inside the multithreaded apartment for one call (module doc, Apartment).
pub(super) struct Apartment {
    entered: bool,
}

/// Keeps the process's multithreaded apartment for the process's life (module doc, Apartment).
fn keep() {
    static KEPT: Once = Once::new();
    KEPT.call_once(|| {
        // SAFETY: no argument. The cookie is never given back, so the apartment stays.
        let kept = unsafe { CoIncrementMTAUsage() };
        if let Err(error) = kept {
            // Each call then sets COM up again, as before; nothing else changes.
            tracing::warn!("The process does not keep its COM apartment: {error}.");
        }
    });
}

impl Apartment {
    pub(super) fn enter() -> io::Result<Self> {
        keep();
        // SAFETY: no reserved argument; balanced by `Drop` on this thread when it succeeds.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(Self { entered: false });
        }
        result.ok().map_err(|error| to_io(&error))?;
        Ok(Self { entered: true })
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.entered {
            // SAFETY: balances the successful CoInitializeEx of `enter` on the same thread; the
            // call's COM objects are released before the guard, which is declared first.
            unsafe { CoUninitialize() };
        }
    }
}

pub(super) fn factory() -> io::Result<IWICImagingFactory> {
    // SAFETY: a plain in-process class activation inside the caller's apartment.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
        .map_err(|error| to_io(&error))
}

pub(super) fn wic<T>(result: windows::core::Result<T>) -> io::Result<T> {
    result.map_err(|error| to_io(&error))
}

/// `rgba` (`width` x `height`, rows without padding) as a baseline JPEG at `quality` (0.0 to 1.0).
pub(crate) fn encode(width: u32, height: u32, rgba: &[u8], quality: f32) -> io::Result<Vec<u8>> {
    let stride = width.checked_mul(4).ok_or_else(|| invalid("the picture is too wide"))?;
    let rows = usize::try_from(height).map_err(|_| invalid("the picture is too high"))?;
    let expected = usize::try_from(stride).map_err(|_| invalid("too wide"))?.checked_mul(rows);
    if width == 0 || height == 0 || expected != Some(rgba.len()) {
        return Err(invalid("the pixels do not match the picture's size"));
    }
    let _apartment = Apartment::enter()?;
    let factory = factory()?;
    // SAFETY: the bitmap copies `rgba`, whose length matches `stride` times `height` (checked).
    let bitmap = wic(unsafe {
        factory.CreateBitmapFromMemory(width, height, &GUID_WICPixelFormat32bppRGBA, stride, rgba)
    })?;
    let bgr = converted(
        &factory,
        &bitmap.cast::<IWICBitmapSource>().map_err(|e| to_io(&e))?,
        &GUID_WICPixelFormat24bppBGR,
    )?;
    // SAFETY: `None` makes a stream that grows as the encoder writes.
    let stream =
        unsafe { SHCreateMemStream(None) }.ok_or_else(|| io::Error::other("no memory stream"))?;
    // SAFETY: the JPEG container format and no preferred vendor.
    let encoder =
        wic(unsafe { factory.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null()) })?;
    // SAFETY: the stream outlives the encoder's use of it below.
    wic(unsafe { encoder.Initialize(&stream, WICBitmapEncoderNoCache) })?;
    let mut frame: Option<IWICBitmapFrameEncode> = None;
    let mut options: Option<IPropertyBag2> = None;
    // SAFETY: both out pointers are valid locals.
    wic(unsafe { encoder.CreateNewFrame(&raw mut frame, &raw mut options) })?;
    let frame = frame.ok_or_else(|| io::Error::other("the encoder gave no frame"))?;
    if let Some(options) = &options {
        set_quality(options, quality)?;
    }
    // SAFETY: the options bag came with this frame (or none, which takes the defaults).
    wic(unsafe { frame.Initialize(options.as_ref()) })?;
    // SAFETY: plain values.
    wic(unsafe { frame.SetSize(width, height) })?;
    let mut format = GUID_WICPixelFormat24bppBGR;
    // SAFETY: a valid GUID the encoder may replace with the format it takes.
    wic(unsafe { frame.SetPixelFormat(&raw mut format) })?;
    // SAFETY: the whole source (no rectangle); WIC converts when the format differs.
    wic(unsafe { frame.WriteSource(&bgr, std::ptr::null()) })?;
    // SAFETY: the frame holds all its pixels now.
    wic(unsafe { frame.Commit() })?;
    // SAFETY: every frame is committed.
    wic(unsafe { encoder.Commit() })?;
    read_all(&stream)
}

/// Sets the encoder's `ImageQuality` option.
fn set_quality(options: &IPropertyBag2, quality: f32) -> io::Result<()> {
    let mut name: Vec<u16> = "ImageQuality".encode_utf16().chain([0]).collect();
    let property = PROPBAG2 { pstrName: PWSTR(name.as_mut_ptr()), ..PROPBAG2::default() };
    let value = VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_R4,
                Anonymous: VARIANT_0_0_0 { fltVal: quality.clamp(0.0, 1.0) },
                ..VARIANT_0_0::default()
            }),
        },
    };
    // SAFETY: one property and one value, both valid for the call; `name` outlives it.
    wic(unsafe { options.Write(1, &raw const property, &raw const value) })
}

/// The bytes the encoder wrote into `stream`.
fn read_all(stream: &IStream) -> io::Result<Vec<u8>> {
    let mut stat = STATSTG::default();
    // SAFETY: a valid out structure; no name is asked for, so none needs freeing.
    wic(unsafe { stream.Stat(&raw mut stat, STATFLAG_NONAME) })?;
    let length =
        u32::try_from(stat.cbSize).map_err(|_| io::Error::other("the JPEG is too large"))?;
    // SAFETY: a seek to the start of a stream we own.
    wic(unsafe { stream.Seek(0, STREAM_SEEK_SET, None) })?;
    let mut bytes = vec![0_u8; usize::try_from(length).unwrap_or(0)];
    let mut read = 0_u32;
    // SAFETY: `bytes` has room for `length` bytes; `read` is a valid out value.
    let result =
        unsafe { stream.Read(bytes.as_mut_ptr().cast::<c_void>(), length, Some(&raw mut read)) };
    wic(result.ok())?;
    bytes.truncate(usize::try_from(read).unwrap_or(0));
    Ok(bytes)
}

/// The width and height a picture's file says it has; none of its pixels is read.
pub(crate) fn size(jpeg: &[u8]) -> io::Result<(u32, u32)> {
    let _apartment = Apartment::enter()?;
    opened(&factory()?, jpeg).map(|(_, size)| size)
}

/// The first frame of a picture's file, and its size.
fn opened(
    factory: &IWICImagingFactory,
    jpeg: &[u8],
) -> io::Result<(IWICBitmapFrameDecode, (u32, u32))> {
    // SAFETY: the stream copies `jpeg`.
    let stream = unsafe { SHCreateMemStream(Some(jpeg)) }
        .ok_or_else(|| io::Error::other("no memory stream"))?;
    // SAFETY: the stream outlives the decoder; no preferred vendor.
    let decoder = wic(unsafe {
        factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
    })?;
    // SAFETY: frame 0 of a JPEG, which has one.
    let frame = wic(unsafe { decoder.GetFrame(0) })?;
    let (mut width, mut height) = (0_u32, 0_u32);
    // SAFETY: valid out values.
    wic(unsafe { frame.GetSize(&raw mut width, &raw mut height) })?;
    if width == 0 || height == 0 {
        return Err(invalid("the JPEG has no pixels"));
    }
    Ok((frame, (width, height)))
}

/// A JPEG's pixels as RGBA, scaled down to at most `max_width` wide with its aspect kept.
pub(crate) fn decode(jpeg: &[u8], max_width: u32) -> io::Result<Rgba> {
    let _apartment = Apartment::enter()?;
    let factory = factory()?;
    let (frame, (mut width, mut height)) = opened(&factory, jpeg)?;
    let _turn = (u64::from(width) * u64::from(height) > LARGE).then(Turn::wait);
    let mut source: IWICBitmapSource = frame.cast().map_err(|e| to_io(&e))?;
    let limit = max_width.max(1);
    if width > limit {
        let fitted_height = u64::from(height) * u64::from(limit) / u64::from(width);
        let fitted = (limit, u32::try_from(fitted_height).unwrap_or(1).max(1));
        // SAFETY: a plain factory call.
        let scaler = wic(unsafe { factory.CreateBitmapScaler() })?;
        // SAFETY: the source lives as long as the scaler reads it.
        wic(unsafe {
            scaler.Initialize(&source, fitted.0, fitted.1, WICBitmapInterpolationModeFant)
        })?;
        source = scaler.cast().map_err(|e| to_io(&e))?;
        (width, height) = fitted;
    }
    if u64::from(width) * u64::from(height) > LARGEST {
        return Err(invalid("the picture is too large"));
    }
    rgba_of(&factory, &source, (width, height))
}

/// The pixels of `source`, `width` x `height`, as RGBA.
pub(super) fn rgba_of(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    (width, height): (u32, u32),
) -> io::Result<Rgba> {
    let rgba = converted(factory, source, &GUID_WICPixelFormat32bppRGBA)?;
    let stride = width.checked_mul(4).ok_or_else(|| invalid("too wide"))?;
    let size =
        usize::try_from(u64::from(stride) * u64::from(height)).map_err(|_| invalid("too large"))?;
    let mut pixels = vec![0_u8; size];
    // SAFETY: the whole picture (no rectangle) into a buffer of `stride` times `height` bytes.
    wic(unsafe { rgba.CopyPixels(std::ptr::null(), stride, &mut pixels) })?;
    Ok(Rgba { width, height, pixels })
}

/// `source` converted to `format`.
pub(super) fn converted(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    format: &windows::core::GUID,
) -> io::Result<IWICBitmapSource> {
    // SAFETY: a plain factory call.
    let converter = wic(unsafe { factory.CreateFormatConverter() })?;
    // SAFETY: the source lives as long as the converter reads it; no palette for RGB formats.
    wic(unsafe {
        converter.Initialize(
            source,
            format,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
    })?;
    converter.cast().map_err(|e| to_io(&e))
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{
        APTTYPE, APTTYPE_MTA, APTTYPEQUALIFIER, APTTYPEQUALIFIER_IMPLICIT_MTA, CoGetApartmentType,
    };

    use super::{Apartment, decode, encode, size};

    /// Regression: each call took COM down behind it, and the next one paid 3 to 4 ms to set it
    /// up again. The test's thread never entered an apartment of its own, so after
    /// a call it is in the kept one only as a guest; without the keep it is in none.
    #[test]
    fn the_apartment_stays_when_a_call_left_it() {
        drop(Apartment::enter().unwrap());
        let (mut kind, mut qualifier) = (APTTYPE::default(), APTTYPEQUALIFIER::default());
        // SAFETY: valid out values.
        unsafe { CoGetApartmentType(&raw mut kind, &raw mut qualifier) }
            .expect("the thread is in the kept apartment");
        assert_eq!((kind, qualifier), (APTTYPE_MTA, APTTYPEQUALIFIER_IMPLICIT_MTA));
    }

    /// Regression: only the width was looked at, so a narrow picture took as much as it was high.
    #[test]
    fn a_picture_with_more_pixels_than_any_of_ours_is_not_read() {
        let mut file = encode(816, 8, &vec![0; 816 * 8 * 4], 0.85).unwrap();
        // Its frame's head (SOF0) promises more lines than the file has, as many as the codec takes.
        let lines = 65_500_u16;
        let head = file.windows(4).position(|own| own == [0xFF, 0xC0, 0, 17]).unwrap();
        file[head + 5..head + 7].copy_from_slice(&lines.to_be_bytes());
        assert_eq!(size(&file).unwrap(), (816, u32::from(lines)));
        let refused = decode(&file, 816).err().expect("it is refused");
        assert!(refused.to_string().contains("too large"), "{refused}");
    }

    #[test]
    fn a_picture_survives_the_round_trip_and_scales_down_on_decode() {
        let (width, height) = (64_u32, 36_u32);
        let pixels: Vec<u8> = (0..width * height).flat_map(|_| [200, 40, 30, 255]).collect();
        let jpeg = encode(width, height, &pixels, 0.85).unwrap();
        assert_eq!(jpeg.get(..2), Some(&[0xFF, 0xD8][..]), "a JPEG starts with SOI");
        let full = decode(&jpeg, 1000).unwrap();
        assert_eq!((full.width, full.height, full.pixels.len()), (64, 36, 64 * 36 * 4));
        let red = full.pixels.as_chunks::<4>().0[600];
        assert!(red[0] > 180 && red[1] < 70 && red[2] < 60 && red[3] == 255, "{red:?}");
        let half = decode(&jpeg, 32).unwrap();
        assert_eq!((half.width, half.height), (32, 18));
        assert!(encode(4, 4, &[0; 3], 0.85).is_err(), "a buffer that misses its size");
        assert!(decode(b"not a jpeg", 100).is_err());
    }
}

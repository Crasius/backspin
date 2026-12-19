//! The menu's text: Inter, the app's font, loaded from the bytes the recorder carries
//! into an isolated `DirectWrite` factory, so the menu uses no system font and looks the same on
//! every machine (rule `ui`, Theme). The font file is `ui-theme`'s; the recorder embeds the same
//! file, since it links no `ui-*` crate. A glyph Inter lacks (a game name in another script)
//! comes from `DirectWrite`'s system fallback.
//!
//! Everything here lives as long as the open menu (the parent's Least RAM): the factory is
//! isolated, so it shares no cache with anything else in the process and is gone with the menu,
//! and the in-memory loader is unregistered when it drops.

use std::io;

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_ISOLATED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory5, IDWriteFontCollection1,
    IDWriteInMemoryFontFileLoader, IDWriteTextFormat,
};
use windows::core::{BOOL, PCWSTR, w};

use super::super::to_io;
use crate::tray::menu::TextStyle;

/// Inter 4.1, variable, SIL OFL 1.1 (`crates/ui-theme/assets/fonts/Inter-OFL.txt`).
const INTER: &[u8] = include_bytes!("../../../../ui-theme/assets/fonts/Inter-Variable.ttf");

/// The family `DirectWrite` makes of the font file: its name (`Inter Variable`) with the optical
/// size of its text instances (`Text`, from its STAT table).
const FAMILY: PCWSTR = w!("Inter Variable Text");

/// The longest line a text is measured on, in pixels (no menu text comes near it).
const MEASURE_WIDTH: f32 = 100_000.0;

/// The three text formats of the menu at one scale.
pub(super) struct Text {
    factory: IDWriteFactory5,
    label: IDWriteTextFormat,
    primary: IDWriteTextFormat,
    key: IDWriteTextFormat,
    // Last: unregistered after the formats and the collection that read through it.
    _loader: Loader,
}

impl Text {
    /// Inter at the menu's sizes for `scale`, in pixels (the render targets draw at 96 DPI).
    pub(super) fn new(scale: f32) -> io::Result<Self> {
        // SAFETY: no pointer is passed; the factory is reference-counted by its wrapper.
        let factory: IDWriteFactory5 =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED) }.map_err(|e| to_io(&e))?;
        let loader = Loader::register(&factory)?;
        let collection = loader.inter()?;
        let format =
            |style: TextStyle, alignment| format(&factory, &collection, style, scale, alignment);
        Ok(Self {
            label: format(TextStyle::Label, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            primary: format(TextStyle::Primary, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            key: format(TextStyle::Key, DWRITE_TEXT_ALIGNMENT_CENTER)?,
            factory,
            _loader: loader,
        })
    }

    pub(super) fn format(&self, style: TextStyle) -> &IDWriteTextFormat {
        match style {
            TextStyle::Label => &self.label,
            TextStyle::Primary => &self.primary,
            TextStyle::Key => &self.key,
        }
    }

    /// The width of `text` in `style`, in pixels.
    pub(super) fn measure(&self, text: &str, style: TextStyle) -> io::Result<f32> {
        let units: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the units and the format outlive the call, which copies the text.
        let layout = unsafe {
            self.factory.CreateTextLayout(&units, self.format(style), MEASURE_WIDTH, MEASURE_WIDTH)
        }
        .map_err(|e| to_io(&e))?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a writable local.
        unsafe { layout.GetMetrics(&raw mut metrics) }.map_err(|e| to_io(&e))?;
        Ok(metrics.widthIncludingTrailingWhitespace)
    }
}

/// The in-memory font loader, registered with the factory until it drops.
struct Loader {
    factory: IDWriteFactory5,
    loader: IDWriteInMemoryFontFileLoader,
}

impl Loader {
    fn register(factory: &IDWriteFactory5) -> io::Result<Self> {
        // SAFETY: no pointer is passed.
        let loader = unsafe { factory.CreateInMemoryFontFileLoader() }.map_err(|e| to_io(&e))?;
        // SAFETY: the loader is live; the factory keeps a reference until it is unregistered.
        unsafe { factory.RegisterFontFileLoader(&loader) }.map_err(|e| to_io(&e))?;
        Ok(Self { factory: factory.clone(), loader })
    }

    /// The collection of Inter's faces: the variable font with its named instances.
    fn inter(&self) -> io::Result<IDWriteFontCollection1> {
        let size =
            u32::try_from(INTER.len()).map_err(|_| io::Error::other("the font is too large"))?;
        // Without an owner the loader keeps a copy of the font; with one it reads the static
        // bytes in place and holds the owner. Any object that holds nothing back serves: a
        // typography object.
        // SAFETY: no pointer is passed.
        let owner = unsafe { self.factory.CreateTypography() }.map_err(|e| to_io(&e))?;
        // SAFETY: the bytes are static and `size` long, so they outlive every reader.
        let file = unsafe {
            self.loader.CreateInMemoryFontFileReference(
                &self.factory,
                INTER.as_ptr().cast(),
                size,
                &owner,
            )
        }
        .map_err(|e| to_io(&e))?;
        // SAFETY: no pointer is passed.
        let builder = unsafe { self.factory.CreateFontSetBuilder() }.map_err(|e| to_io(&e))?;
        // SAFETY: the file reference is live.
        unsafe { builder.AddFontFile(&file) }.map_err(|e| to_io(&e))?;
        // SAFETY: no pointer is passed.
        let set = unsafe { builder.CreateFontSet() }.map_err(|e| to_io(&e))?;
        // SAFETY: the set is live.
        let collection =
            unsafe { self.factory.CreateFontCollectionFromFontSet(&set) }.map_err(|e| to_io(&e))?;
        let (mut index, mut exists) = (0, BOOL::default());
        // SAFETY: the name is a static NUL-terminated string; both outputs are writable locals.
        unsafe { collection.FindFamilyName(FAMILY, &raw mut index, &raw mut exists) }
            .map_err(|e| to_io(&e))?;
        if !exists.as_bool() {
            let found = families(&collection).join(", ");
            let message =
                format!("the embedded font has no family Inter Variable Text, only: {found}");
            return Err(io::Error::other(message));
        }
        Ok(collection)
    }
}

/// The family names of `collection`, for the error that the expected one is missing.
fn families(collection: &IDWriteFontCollection1) -> Vec<String> {
    // SAFETY: no pointer is passed.
    let count = unsafe { collection.GetFontFamilyCount() };
    let name = |index: u32| -> Option<String> {
        // SAFETY: the index is below the count.
        let family = unsafe { collection.GetFontFamily(index) }.ok()?;
        // SAFETY: no pointer is passed.
        let names = unsafe { family.GetFamilyNames() }.ok()?;
        // SAFETY: the first name always exists in a family's names.
        let length = unsafe { names.GetStringLength(0) }.ok()?;
        let mut units = vec![0; usize::try_from(length).ok()? + 1];
        // SAFETY: `units` has room for the name and its NUL.
        unsafe { names.GetString(0, &mut units) }.ok()?;
        units.pop();
        Some(String::from_utf16_lossy(&units))
    };
    (0..count).filter_map(name).collect()
}

impl Drop for Loader {
    fn drop(&mut self) {
        // SAFETY: the loader was registered with this factory in `register`, once.
        if let Err(e) = unsafe { self.factory.UnregisterFontFileLoader(&self.loader) } {
            tracing::debug!("the menu's font loader stays registered: {e}");
        }
    }
}

/// Inter in `style` at `scale`, one line, centred vertically on its rectangle.
fn format(
    factory: &IDWriteFactory5,
    collection: &IDWriteFontCollection1,
    style: TextStyle,
    scale: f32,
    alignment: DWRITE_TEXT_ALIGNMENT,
) -> io::Result<IDWriteTextFormat> {
    let weight = DWRITE_FONT_WEIGHT(i32::from(style.weight()));
    // SAFETY: the family and locale names are static NUL-terminated strings; the collection
    // is live.
    let format = unsafe {
        factory.CreateTextFormat(
            FAMILY,
            collection,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            style.size() * scale,
            w!("en-us"),
        )
    }
    .map_err(|e| to_io(&e))?;
    // SAFETY: plain values on the live format.
    unsafe { format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP) }.map_err(|e| to_io(&e))?;
    // SAFETY: as above.
    unsafe { format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER) }
        .map_err(|e| to_io(&e))?;
    // SAFETY: as above.
    unsafe { format.SetTextAlignment(alignment) }.map_err(|e| to_io(&e))?;
    Ok(format)
}

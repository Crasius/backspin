//! The menu's icons as coverage: each part of an icon's drawing (`tray::menu::IconParts`, which
//! says why there are parts) becomes an SVG document of the icon's pixel size, which
//! `Direct2D` draws into a small memory bitmap; its alpha is the part's coverage, and
//! `tray::menu::compose` joins the parts. This runs once per row when the menu opens; the
//! bitmap and its target are gone before the menu shows.

use std::ffi::c_void;
use std::io;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
};
use windows::Win32::Graphics::Direct2D::{ID2D1DCRenderTarget, ID2D1DeviceContext5, ID2D1Factory};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GdiFlush, HBITMAP, HDC, HGDIOBJ, SelectObject,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::Interface;

use super::super::{size_u32, to_io};
use super::paint::target_properties;
use crate::tray::MenuIcon;
use crate::tray::menu::{IconParts, compose, document};

/// The coverage of `icon` `side` pixels square, one byte per pixel, rows top-down.
pub(super) fn coverage(factory: &ID2D1Factory, icon: MenuIcon, side: u16) -> io::Result<Vec<u8>> {
    let parts = IconParts::of(icon);
    let canvas = Canvas::new(factory, side)?;
    let body = canvas.draw(&parts.body)?;
    let cuts = parts.cuts.as_deref().map(|cuts| canvas.draw(cuts)).transpose()?;
    let base = parts.base.as_deref().map(|base| canvas.draw(base)).transpose()?;
    Ok(compose(&body, cuts.as_deref(), base.as_deref()))
}

/// A memory device context with a top-down 32-bit bitmap `side` pixels square and a target
/// that draws into it with alpha; all freed on drop.
struct Canvas {
    side: u16,
    dc: HDC,
    bitmap: HBITMAP,
    /// The context's own bitmap, put back before the context is deleted.
    old: HGDIOBJ,
    bits: *const u8,
    target: ID2D1DCRenderTarget,
    context: ID2D1DeviceContext5,
}

impl Canvas {
    fn new(factory: &ID2D1Factory, side: u16) -> io::Result<Self> {
        let width = i32::from(side);
        let header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_u32::<BITMAPINFOHEADER>(),
                biWidth: width,
                // Negative: rows top-down.
                biHeight: -width,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let properties = target_properties(D2D1_ALPHA_MODE_PREMULTIPLIED);
        // SAFETY: `properties` is a complete local that outlives the call.
        let target = unsafe { factory.CreateDCRenderTarget(&raw const properties) }
            .map_err(|e| to_io(&e))?;
        let context: ID2D1DeviceContext5 = target.cast().map_err(|e| to_io(&e))?;
        // SAFETY: a memory context compatible with the screen; deleted on drop.
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            return Err(io::Error::other("no memory device context for the menu's icons"));
        }
        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: `header` describes a 32-bit top-down DIB and outlives the call; `bits` is a
        // writable local that receives the address of the section's pixels.
        let made = unsafe {
            CreateDIBSection(Some(dc), &raw const header, DIB_RGB_COLORS, &raw mut bits, None, 0)
        };
        let bitmap = match made {
            Ok(bitmap) if !bits.is_null() => bitmap,
            Ok(_) | Err(_) => {
                // SAFETY: the context was created above and is deleted once, here.
                let _deleted = unsafe { DeleteDC(dc) };
                return Err(io::Error::other("no bitmap for the menu's icons"));
            }
        };
        // SAFETY: context and bitmap are live; the old object is put back on drop.
        let old = unsafe { SelectObject(dc, HGDIOBJ::from(bitmap)) };
        Ok(Self { side, dc, bitmap, old, bits: bits.cast_const().cast(), target, context })
    }

    /// The coverage of the document of `content` (one byte per pixel).
    fn draw(&self, content: &str) -> io::Result<Vec<u8>> {
        let text = document(content, self.side);
        // SAFETY: the bytes outlive the call, which copies them into the stream.
        let stream = unsafe { SHCreateMemStream(Some(text.as_bytes())) }
            .ok_or_else(|| io::Error::other("no memory stream for an icon"))?;
        let side = f32::from(self.side);
        let bounds =
            RECT { left: 0, top: 0, right: i32::from(self.side), bottom: i32::from(self.side) };
        // SAFETY: the memory context is live; `bounds` is a local.
        unsafe { self.target.BindDC(self.dc, &raw const bounds) }.map_err(|e| to_io(&e))?;
        let viewport = D2D_SIZE_F { width: side, height: side };
        // SAFETY: the stream is live; the document copies what it parses.
        let svg =
            unsafe { self.context.CreateSvgDocument(&stream, viewport) }.map_err(|e| to_io(&e))?;
        let clear = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
        // SAFETY: the target is live; BeginDraw and EndDraw pair up below.
        unsafe { self.target.BeginDraw() };
        // SAFETY: the colour is a local.
        unsafe { self.target.Clear(Some(&raw const clear)) };
        // SAFETY: the document was made by this context.
        unsafe { self.context.DrawSvgDocument(&svg) };
        // SAFETY: ends the draw begun above; no tags are asked for.
        unsafe { self.target.EndDraw(None, None) }.map_err(|e| to_io(&e))?;
        // SAFETY: no arguments; GDI's batch is written into the bitmap before it is read.
        let _flushed = unsafe { GdiFlush() };
        let pixels = usize::from(self.side) * usize::from(self.side);
        // SAFETY: the section holds `side * side` 32-bit pixels at `bits` while the bitmap
        // lives (until this canvas drops); nothing writes to it during the read.
        let bytes = unsafe { std::slice::from_raw_parts(self.bits, pixels * 4) };
        Ok(bytes.iter().skip(3).step_by(4).copied().collect())
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: puts the context's own bitmap back, so ours is selected nowhere.
        let _ours = unsafe { SelectObject(self.dc, self.old) };
        // SAFETY: the bitmap was created in `new`, is no longer selected and is deleted once.
        if !unsafe { DeleteObject(HGDIOBJ::from(self.bitmap)) }.as_bool() {
            tracing::debug!("an icon bitmap of the menu was not deleted");
        }
        // SAFETY: the context was created in `new` and is deleted once, here.
        if !unsafe { DeleteDC(self.dc) }.as_bool() {
            tracing::debug!("the menu's icon context was not deleted");
        }
    }
}

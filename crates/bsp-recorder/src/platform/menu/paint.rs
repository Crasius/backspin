//! The menu's pixels: `Direct2D` draws the laid-out `Menu` (`crate::tray::menu`) onto any render
//! target, the window's through a device-context target and a shot's through a WIC bitmap (the
//! tests), so both come from the same drawing code.
//!
//! The window's target is a software one bound to the window's device context: the menu is a
//! few hundred pixels square and redrawn only when the highlight moves, so the CPU draws it in a
//! moment, and the menu never makes a `Direct3D` device on the GPU a game is using. Text is
//! drawn with grayscale anti-aliasing, as the app's egui text is. Every target draws at 96 DPI,
//! so one DIP is one pixel and the layout's whole pixels stay whole.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::io;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
    D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_BITMAP_PROPERTIES,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1Bitmap,
    ID2D1DCRenderTarget, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC;

use super::super::to_io;
use super::icons;
use super::text::Text;
use crate::tray::MenuIcon;
use crate::tray::menu::{ItemRow, Menu, Rect, Row, TextStyle, colours, metrics};

/// The render targets' DPI: one DIP is one pixel (module doc).
const PIXEL_DPI: f32 = 96.0;

/// The `Direct2D` and `DirectWrite` objects of one open menu.
pub(super) struct Painter {
    target: ID2D1DCRenderTarget,
    text: Text,
    /// The coverage of each icon at each side in pixels that a page of this menu has shown
    /// ([`Self::prepare`]): a few hundred bytes for each, gone with the menu.
    icons: HashMap<(MenuIcon, u16), Vec<u8>>,
}

impl Painter {
    pub(super) fn new(scale: f32) -> io::Result<Self> {
        // SAFETY: no options; the factory is reference-counted by its wrapper.
        let factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
                .map_err(|e| to_io(&e))?;
        let properties = target_properties(D2D1_ALPHA_MODE_IGNORE);
        // SAFETY: `properties` is a complete local that outlives the call.
        let target = unsafe { factory.CreateDCRenderTarget(&raw const properties) }
            .map_err(|e| to_io(&e))?;
        Ok(Self { target, text: Text::new(scale)?, icons: HashMap::new() })
    }

    /// Draws the icons of `menu`'s rows at their sizes, once, before the first draw.
    pub(super) fn prepare(&mut self, menu: &Menu) -> io::Result<()> {
        let factory = self.factory()?;
        for (icon, rect, _) in menu.rows().iter().filter_map(Row::item).flat_map(ItemRow::icons) {
            if let Entry::Vacant(free) = self.icons.entry((icon, side(rect))) {
                let side = free.key().1;
                free.insert(icons::coverage(&factory, icon, side)?);
            }
        }
        Ok(())
    }

    /// The factory of the window's target.
    pub(super) fn factory(&self) -> io::Result<ID2D1Factory> {
        // SAFETY: no pointer is passed; the factory comes back reference-counted.
        unsafe { self.target.GetFactory() }.map_err(|e| to_io(&e))
    }

    pub(super) fn measure(&self, text: &str, style: TextStyle) -> io::Result<f32> {
        self.text.measure(text, style)
    }

    /// Draws `menu` into `dc` (the window's), from its top left.
    pub(super) fn paint_dc(&self, dc: HDC, menu: &Menu) -> io::Result<()> {
        let (right, bottom) = menu.size();
        let bounds = RECT { left: 0, top: 0, right, bottom };
        // SAFETY: the device context is live for the call; `bounds` is a local.
        unsafe { self.target.BindDC(dc, &raw const bounds) }.map_err(|e| to_io(&e))?;
        // The window's corners outside the rounded outline are cut by Windows 11 and stay in
        // the surface's colour on Windows 10.
        self.draw(&self.target, menu, colour(colours::SURFACE, 1.0))
    }

    /// Draws `menu` on `target` after clearing it to `clear`.
    pub(super) fn draw(
        &self,
        target: &ID2D1RenderTarget,
        menu: &Menu,
        clear: D2D1_COLOR_F,
    ) -> io::Result<()> {
        // Made before the drawing starts, so a failure leaves no draw open.
        let brush = brush(target)?;
        let mut icons = Vec::new();
        for (icon, rect, colour) in
            menu.rows().iter().filter_map(Row::item).flat_map(ItemRow::icons)
        {
            if let Some(coverage) = self.icons.get(&(icon, side(rect))) {
                icons.push((icon_bitmap(target, rect, colour, coverage)?, rect));
            }
        }
        // SAFETY: the target is live; BeginDraw and EndDraw pair up below.
        unsafe { target.BeginDraw() };
        // SAFETY: a plain value.
        unsafe { target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
        // SAFETY: the colour is a local.
        unsafe { target.Clear(Some(&raw const clear)) };
        let line = pixels(menu.line());
        let draw = Draw { target, brush: &brush, scale: menu.scale(), line };
        draw.surface(menu);
        for (index, row) in menu.rows().iter().enumerate() {
            match row {
                Row::Item(row) => draw.item(row, &self.text, menu.highlight() == Some(index)),
                Row::Separator(line) => draw.fill(*line, colours::LINE),
            }
        }
        for (icon, rect) in &icons {
            draw.icon(icon, *rect);
        }
        // SAFETY: ends the draw begun above; no tags are asked for.
        unsafe { target.EndDraw(None, None) }.map_err(|e| to_io(&e))
    }
}

/// The calls of one draw.
struct Draw<'a> {
    target: &'a ID2D1RenderTarget,
    brush: &'a ID2D1SolidColorBrush,
    scale: f32,
    /// The thickness of the menu's lines in pixels.
    line: f32,
}

impl Draw<'_> {
    /// The rounded surface and its line.
    fn surface(&self, menu: &Menu) {
        let (width, height) = menu.size();
        let corner = metrics::CORNER * self.scale;
        let whole = Rect { left: 0, top: 0, right: width, bottom: height };
        self.round(whole, corner, colours::SURFACE, 1.0);
        let (line, half) = (self.line, self.line / 2.0);
        let outline = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: half,
                top: half,
                right: pixels(width) - half,
                bottom: pixels(height) - half,
            },
            radiusX: corner - half,
            radiusY: corner - half,
        };
        self.paint(colours::LINE, 1.0);
        // SAFETY: the rectangle is a local; the brush belongs to this target.
        unsafe { self.target.DrawRoundedRectangle(&raw const outline, self.brush, line, None) };
    }

    fn icon(&self, icon: &ID2D1Bitmap, rect: Rect) {
        let place = rect_f(rect);
        // SAFETY: the bitmap was made on this target; the rectangle is a local.
        unsafe {
            self.target.DrawBitmap(
                icon,
                Some(&raw const place),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
            );
        };
    }

    fn item(&self, row: &ItemRow, text: &Text, highlighted: bool) {
        if highlighted {
            self.round(row.rect, metrics::ROW_CORNER * self.scale, colours::HOVER, 1.0);
        }
        self.text(&row.item.label, text, row.style(), row.text, row.text_colour());
        if let (Some(key), Some(label)) = (row.key, &row.item.key) {
            let (line, half) = (self.line, self.line / 2.0);
            let cap = D2D1_ROUNDED_RECT {
                rect: inset(rect_f(key), half),
                radiusX: metrics::KEY_CORNER * self.scale - half,
                radiusY: metrics::KEY_CORNER * self.scale - half,
            };
            self.paint(colours::LINE, 1.0);
            // SAFETY: the rectangle is a local; the brush belongs to this target.
            unsafe { self.target.DrawRoundedRectangle(&raw const cap, self.brush, line, None) };
            self.text(label, text, TextStyle::Key, key, row.key_colour());
        }
        if let Some(switch) = row.switch {
            let (track, opacity) = row.switch_paint(switch);
            self.round(switch.track, pixels(switch.track.height()) / 2.0, track, opacity);
            self.round(switch.knob, pixels(switch.knob.height()) / 2.0, colours::KNOB, opacity);
        }
    }

    fn text(&self, text: &str, fonts: &Text, style: TextStyle, rect: Rect, rgb: u32) {
        let units: Vec<u16> = text.encode_utf16().collect();
        let place = rect_f(rect);
        self.paint(rgb, 1.0);
        // SAFETY: the units, the format and the rectangle outlive the call; the brush belongs to
        // this target.
        unsafe {
            self.target.DrawText(
                &units,
                fonts.format(style),
                &raw const place,
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        };
    }

    fn fill(&self, rect: Rect, rgb: u32) {
        let place = rect_f(rect);
        self.paint(rgb, 1.0);
        // SAFETY: the rectangle is a local; the brush belongs to this target.
        unsafe { self.target.FillRectangle(&raw const place, self.brush) };
    }

    fn round(&self, rect: Rect, corner: f32, rgb: u32, opacity: f32) {
        let shape = D2D1_ROUNDED_RECT { rect: rect_f(rect), radiusX: corner, radiusY: corner };
        self.paint(rgb, opacity);
        // SAFETY: the rectangle is a local; the brush belongs to this target.
        unsafe { self.target.FillRoundedRectangle(&raw const shape, self.brush) };
    }

    /// Sets the brush's colour and opacity.
    fn paint(&self, rgb: u32, opacity: f32) {
        let colour = colour(rgb, 1.0);
        // SAFETY: the colour is a local.
        unsafe { self.brush.SetColor(&raw const colour) };
        // SAFETY: a plain value.
        unsafe { self.brush.SetOpacity(opacity) };
    }
}

/// The properties of a target that draws at [`PIXEL_DPI`] in the CPU, with `alpha`.
pub(super) fn target_properties(
    alpha: windows::Win32::Graphics::Direct2D::Common::D2D1_ALPHA_MODE,
) -> D2D1_RENDER_TARGET_PROPERTIES {
    D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: alpha },
        dpiX: PIXEL_DPI,
        dpiY: PIXEL_DPI,
        usage: D2D1_RENDER_TARGET_USAGE_NONE,
        minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
    }
}

fn brush(target: &ID2D1RenderTarget) -> io::Result<ID2D1SolidColorBrush> {
    let start = colour(colours::SURFACE, 1.0);
    // SAFETY: the colour is a local; no brush properties.
    unsafe { target.CreateSolidColorBrush(&raw const start, None) }.map_err(|e| to_io(&e))
}

/// The side of an icon's square in pixels.
fn side(rect: Rect) -> u16 {
    u16::try_from(rect.width()).unwrap_or(0).max(1)
}

/// An icon for the square `rect` in its colour: its coverage times the colour, premultiplied BGRA.
fn icon_bitmap(
    target: &ID2D1RenderTarget,
    rect: Rect,
    colour: u32,
    coverage: &[u8],
) -> io::Result<ID2D1Bitmap> {
    let side = u32::from(side(rect));
    let [r, g, b] = rgb(colour);
    let times = |channel: u8, alpha: u8| {
        let product = (u16::from(channel) * u16::from(alpha) + 127) / 255;
        u8::try_from(product).unwrap_or(u8::MAX)
    };
    let pixels: Vec<u8> =
        coverage.iter().flat_map(|&a| [times(b, a), times(g, a), times(r, a), a]).collect();
    let properties = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: PIXEL_DPI,
        dpiY: PIXEL_DPI,
    };
    let extent = D2D_SIZE_U { width: side, height: side };
    if pixels.len() != usize::try_from(side * side * 4).unwrap_or(0) {
        return Err(io::Error::other("an icon's coverage does not fit its square"));
    }
    // SAFETY: `pixels` holds `side` rows of `side * 4` bytes (checked above) and outlives the
    // call, which copies them.
    unsafe {
        target.CreateBitmap(extent, Some(pixels.as_ptr().cast()), side * 4, &raw const properties)
    }
    .map_err(|e| to_io(&e))
}

fn rgb(rgb: u32) -> [u8; 3] {
    let [_, r, g, b] = rgb.to_be_bytes();
    [r, g, b]
}

fn colour(value: u32, a: f32) -> D2D1_COLOR_F {
    let [r, g, b] = rgb(value);
    let unit = |channel: u8| f32::from(channel) / 255.0;
    D2D1_COLOR_F { r: unit(r), g: unit(g), b: unit(b), a }
}

fn rect_f(rect: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: pixels(rect.left),
        top: pixels(rect.top),
        right: pixels(rect.right),
        bottom: pixels(rect.bottom),
    }
}

fn inset(rect: D2D_RECT_F, by: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.left + by,
        top: rect.top + by,
        right: rect.right - by,
        bottom: rect.bottom - by,
    }
}

/// A pixel position as `Direct2D` takes it. Menu positions are a few thousand pixels at most.
#[expect(clippy::cast_precision_loss, reason = "menu positions are far below 2^24")]
fn pixels(value: i32) -> f32 {
    value as f32
}

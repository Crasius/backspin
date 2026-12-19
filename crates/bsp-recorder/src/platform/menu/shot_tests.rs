//! The menu drawn offscreen, without a window: through a WIC bitmap (the shots) and through a
//! memory device context (the window's way), from the same drawing code. With `BSP_SHOTS` naming a
//! folder, the WIC renders go there as PNGs to look at (rule `ui`, Acceptance; never into the
//! repository):
//!
//! ```text
//! BSP_SHOTS=tmp/shots/tray-menu cargo test -p bsp-recorder shot -- --nocapture
//! ```
//!
//! The PNGs show the menu as drawn: Windows adds the outline's rounding and the shadow to the
//! real window.

use std::ffi::c_void;
use std::fmt::Write as _;
use std::io;
use std::path::Path;

use bsp_model::control::PipelineStatus;
use bsp_model::game::{DetectedGame, Discovery, GameId, GameStore};
use bsp_model::settings::Settings;
use bsp_model::stats::RecorderState;
use bsp_model::time::WallTime;
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, HGDIOBJ, SelectObject,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA,
    IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::PCWSTR;

use super::icons::coverage;
use super::paint::{Painter, target_properties};
use crate::platform::{size_u32, wide};
use crate::tray::menu::{Menu, MenuInput, Row};
use crate::tray::{MenuEntry, MenuIcon, TrayView};

/// The variable that switches the PNGs on: the folder they go to.
const SHOTS: &str = "BSP_SHOTS";

fn entries(state: RecorderState, detected: &[DetectedGame]) -> Vec<MenuEntry> {
    let status = PipelineStatus { state, ..PipelineStatus::default() };
    TrayView::new(&status, &[], None, &Settings::default(), detected).menu
}

fn aim_trainer() -> DetectedGame {
    DetectedGame {
        id: GameId::new("FPSAimTrainer"),
        name: "FPSAimTrainer".to_owned(),
        found: Discovery::Store(GameStore::Steam),
        executables: vec!["FPSAimTrainer.exe".to_owned()],
        first_seen: WallTime::from_unix_millis(1),
        last_seen: WallTime::from_unix_millis(2),
        record: true,
        judged: true,
        misses: 0,
    }
}

/// The three states of the brief: CS2 buffering with the pointer on Save clip, no game, and a
/// detected game with its "Don't record"; each at 100 % and 150 %.
fn cases() -> Vec<(&'static str, Vec<MenuEntry>, Option<usize>)> {
    let cs2 = RecorderState::Buffering { game: GameId::new("cs2") };
    let aim = RecorderState::Buffering { game: GameId::new("FPSAimTrainer") };
    vec![
        ("cs2-buffering-hover-save", entries(cs2, &[]), Some(2)),
        ("no-game", entries(RecorderState::WaitingForGame, &[]), None),
        ("detected-dont-record", entries(aim, &[aim_trainer()]), None),
    ]
}

fn laid_out(
    painter: &mut Painter,
    entries: &[MenuEntry],
    scale: f32,
    hover: Option<usize>,
) -> Menu {
    let mut menu = Menu::new(entries, scale, |text, style| painter.measure(text, style)).unwrap();
    painter.prepare(&menu).unwrap();
    if let Some(Row::Item(row)) = hover.and_then(|index| menu.rows().get(index)).cloned() {
        let (x, y) =
            (row.rect.left.midpoint(row.rect.right), row.rect.top.midpoint(row.rect.bottom));
        menu.handle(MenuInput::Move { x, y });
    }
    menu
}

/// The window's drawing (a memory device context) equals the shot's (a WIC bitmap) on every
/// opaque pixel; with `BSP_SHOTS` set the shots are written (module doc).
#[test]
fn the_menu_draws_the_same_offscreen_as_in_its_window_and_writes_shots() {
    // SAFETY: no reserved pointer; this test thread joins the multithreaded apartment for WIC.
    let joined = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    assert!(joined.is_ok(), "{joined:?}");
    let folder = std::env::var_os(SHOTS).map(std::path::PathBuf::from);
    if let Some(folder) = &folder {
        std::fs::create_dir_all(folder).unwrap();
    }
    for (name, entries, hover) in cases() {
        for (scale, percent) in [(1.0, 100), (1.5, 150)] {
            let mut painter = Painter::new(scale).unwrap();
            let menu = laid_out(&mut painter, &entries, scale, hover);
            let path = folder
                .as_ref()
                .map(|folder| folder.join(format!("tray-menu-{name}-{percent}.png")));
            let shot = render_wic(&painter, &menu, path.as_deref()).unwrap();
            let window = render_dc(&painter, &menu).unwrap();
            let (width, _) = menu.size();
            let mut opaque = 0;
            let pairs = shot.as_chunks::<4>().0.iter().zip(window.as_chunks::<4>().0);
            for (index, (shot, window)) in pairs.enumerate() {
                if shot[3] == u8::MAX {
                    opaque += 1;
                    let near = shot[..3].iter().zip(&window[..3]).all(|(a, b)| a.abs_diff(*b) <= 2);
                    let (x, y) = (
                        index % usize::try_from(width).unwrap(),
                        index / usize::try_from(width).unwrap(),
                    );
                    assert!(
                        near,
                        "{name} {percent} %: pixel {x},{y} {shot:?} in the shot, {window:?} in the window"
                    );
                }
            }
            assert!(opaque > shot.len() / 4 * 9 / 10, "{name}: the menu fills its rectangle");
            if let Some(path) = path {
                println!("shot: {}", path.display());
            }
        }
    }
}

/// The working set and the private bytes around six openings of one menu the window's way
/// (its objects made, the menu laid out and drawn into a device context, everything dropped),
/// printed for the RAM numbers of the change. No bound is asserted: test threads beside it move
/// the numbers.
/// Run it alone: `cargo test -p bsp-recorder --lib memory -- --ignored --nocapture
/// --test-threads=1`.
#[test]
#[ignore = "measure: prints the process's memory around six menu openings, asserts nothing"]
fn the_menu_memory_is_given_back_when_it_closes() {
    let entries = cases().swap_remove(0).1;
    let mut line = format!("working set / private (KiB): {} before", memory());
    for opening in 1..=6 {
        let mut painter = Painter::new(1.0).unwrap();
        let menu = laid_out(&mut painter, &entries, 1.0, Some(2));
        render_dc(&painter, &menu).unwrap();
        let open = memory();
        drop((painter, menu));
        write!(line, ", open {opening}: {open}, closed: {}", memory()).unwrap();
    }
    println!("{line}");
}

/// Every menu icon draws inside its box and covers a real part of it, at 100 % and 150 %
/// (rule `ui`, UL-16), and the floppy disk's cut-outs, a mask Direct2D does not draw, stay clear.
#[test]
fn every_menu_icon_is_drawn_inside_its_box_with_its_cut_outs() {
    let factory = Painter::new(1.0).unwrap().factory().unwrap();
    let icons = [
        MenuIcon::Open,
        MenuIcon::Save,
        MenuIcon::Replay,
        MenuIcon::Record,
        MenuIcon::Prohibit,
        MenuIcon::Quit,
    ];
    for icon in icons {
        for side in [18_u16, 27] {
            let alpha = coverage(&factory, icon, side).unwrap();
            assert_eq!(alpha.len(), usize::from(side) * usize::from(side));
            let covered: u32 = alpha.iter().map(|&a| u32::from(a)).sum();
            let share = f64::from(covered) / (f64::from(side) * f64::from(side) * 255.0);
            assert!((0.08..0.8).contains(&share), "{icon:?} at {side}: {share:.3}");
        }
    }
    let floppy = coverage(&factory, MenuIcon::Save, 24).unwrap();
    assert_eq!(floppy[6 * 24 + 11], 0, "the shutter's hole");
    assert_eq!(floppy[15 * 24 + 12], 0, "the label's hole");
    assert_eq!(floppy[20 * 24 + 10], 255, "the body");
}

/// The menu through a WIC bitmap, premultiplied BGRA rows top-down; written to `png` too.
fn render_wic(painter: &Painter, menu: &Menu, png: Option<&Path>) -> io::Result<Vec<u8>> {
    let (width, height) = menu.size();
    let width = u32::try_from(width).map_err(io::Error::other)?;
    let height = u32::try_from(height).map_err(io::Error::other)?;
    // SAFETY: a class id and an interface the call fills in; COM is initialised on this thread.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }?;
    // SAFETY: the pixel format is a static GUID.
    let bitmap = unsafe {
        wic.CreateBitmap(width, height, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
    }?;
    let properties = target_properties(D2D1_ALPHA_MODE_PREMULTIPLIED);
    let factory = painter.factory()?;
    // SAFETY: the bitmap is live; `properties` is a local.
    let target = unsafe { factory.CreateWicBitmapRenderTarget(&bitmap, &raw const properties) }?;
    let clear = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
    painter.draw(&target, menu, clear)?;
    let mut pixels = vec![0; usize::try_from(width * height * 4).map_err(io::Error::other)?];
    // SAFETY: the whole bitmap into a buffer of its size with its stride.
    unsafe { bitmap.CopyPixels(std::ptr::null(), width * 4, &mut pixels) }?;
    let Some(png) = png else { return Ok(pixels) };
    let name = wide(&png.to_string_lossy());
    // SAFETY: no pointer is passed.
    let stream = unsafe { wic.CreateStream() }?;
    // SAFETY: the name is NUL-terminated and outlives the call.
    unsafe { stream.InitializeFromFilename(PCWSTR(name.as_ptr()), GENERIC_WRITE.0) }?;
    // SAFETY: a static GUID; no preferred vendor.
    let encoder = unsafe { wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()) }?;
    // SAFETY: the stream is live.
    unsafe { encoder.Initialize(&stream, WICBitmapEncoderNoCache) }?;
    let (mut frame, mut options) = (None, None);
    // SAFETY: both outputs are writable locals.
    unsafe { encoder.CreateNewFrame(&raw mut frame, &raw mut options) }?;
    let frame = frame.ok_or_else(|| io::Error::other("no PNG frame"))?;
    // SAFETY: the options came with the frame.
    unsafe { frame.Initialize(options.as_ref()) }?;
    // SAFETY: plain values.
    unsafe { frame.SetSize(width, height) }?;
    let mut format = GUID_WICPixelFormat32bppPBGRA;
    // SAFETY: a writable local; the encoder may change it to the format it writes.
    unsafe { frame.SetPixelFormat(&raw mut format) }?;
    // SAFETY: the bitmap is live; no rectangle: all of it.
    unsafe { frame.WriteSource(&bitmap, std::ptr::null()) }?;
    // SAFETY: no arguments.
    unsafe { frame.Commit() }?;
    // SAFETY: no arguments.
    unsafe { encoder.Commit() }?;
    Ok(pixels)
}

/// The menu through a memory device context with a top-down 32-bit DIB, as the window draws.
fn render_dc(painter: &Painter, menu: &Menu) -> io::Result<Vec<u8>> {
    let (width, height) = menu.size();
    let header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_u32::<BITMAPINFOHEADER>(),
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    // SAFETY: a device context compatible with the screen; deleted below.
    let dc = unsafe { CreateCompatibleDC(None) };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: `header` describes a 32-bit top-down DIB and outlives the call; `bits` is a local.
    let bitmap = unsafe {
        CreateDIBSection(Some(dc), &raw const header, DIB_RGB_COLORS, &raw mut bits, None, 0)
    }?;
    // SAFETY: the bitmap and the context are live; the old object is selected back below.
    let old = unsafe { SelectObject(dc, HGDIOBJ::from(bitmap)) };
    let drawn = painter.paint_dc(dc, menu);
    let len = usize::try_from(width * height * 4).map_err(io::Error::other)?;
    // SAFETY: the section holds `width * height` 32-bit pixels at `bits`, drawn and flushed by
    // EndDraw; they are copied before the bitmap is deleted.
    let pixels = unsafe { std::slice::from_raw_parts(bits.cast::<u8>(), len) }.to_vec();
    // SAFETY: puts back the context's own bitmap.
    unsafe { SelectObject(dc, old) };
    // SAFETY: the bitmap is no longer selected and is deleted once.
    assert!(unsafe { DeleteObject(HGDIOBJ::from(bitmap)) }.as_bool());
    // SAFETY: the context was created above and is deleted once.
    assert!(unsafe { DeleteDC(dc) }.as_bool());
    drawn.map(|()| pixels)
}

/// The process's working set and private bytes, in KiB, as `working / private`.
fn memory() -> String {
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_u32::<PROCESS_MEMORY_COUNTERS>(),
        ..PROCESS_MEMORY_COUNTERS::default()
    };
    // SAFETY: no arguments; the pseudo handle needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: the handle names this process; `counters` is a writable local with its size.
    assert!(unsafe { K32GetProcessMemoryInfo(process, &raw mut counters, counters.cb) }.as_bool());
    format!("{} / {}", counters.WorkingSetSize / 1024, counters.PagefileUsage / 1024)
}

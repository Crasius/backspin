//! Rasterizes the Backspin icon from its SVG master `assets/icon/backspin.svg` into the
//! committed `backspin.ico` (embedded in both exes by their build scripts) and
//! `backspin-64.png` (the window icon), plus a preview sheet on the Windows light and dark
//! backgrounds. A dev tool:
//!
//! ```text
//! cargo run -p render-icon
//! ```
//!
//! The preview lands in `tmp/app-icon/preview.png`: every size 1:1, then 16, 24 and 32 px
//! magnified to check single pixels.

use std::path::{Path, PathBuf};

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::{ExtendedColorType, Rgba, RgbaImage, imageops};

/// The sizes Windows asks an icon for: small icons and the taskbar at every scale, Explorer's
/// views up to the jumbo 256.
const ICO_SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 96, 256];
const PREVIEW_SIZES: [u32; 6] = [16, 20, 24, 32, 48, 256];
const MAGNIFIED: [(u32, u32); 3] = [(16, 8), (24, 6), (32, 4)];
/// Windows 11 taskbar and Explorer backgrounds in light and dark mode.
const BACKGROUNDS: [[u8; 3]; 2] = [[0xF3, 0xF3, 0xF3], [0x20, 0x20, 0x20]];
const GAP: u32 = 24;

#[expect(clippy::print_stdout, reason = "a dev tool that says what it wrote")]
fn main() {
    // At run time, not `env!`: a build seeded from another checkout would write into that
    // checkout (rule `testing`, Placement).
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
        .expect("run it with `cargo run -p render-icon`, which names the package folder");
    let workspace = PathBuf::from(manifest)
        .parent()
        .and_then(Path::parent)
        .expect("the tool lives in <workspace>/tools/render-icon")
        .to_path_buf();
    let icon_dir = workspace.join("assets/icon");
    let master = parse(&icon_dir.join("backspin.svg"));
    let frames: Vec<IcoFrame<'static>> = ICO_SIZES
        .iter()
        .map(|&size| {
            let image = render(&master, size);
            IcoFrame::as_png(image.as_raw(), size, size, ExtendedColorType::Rgba8)
                .expect("encode an icon frame")
        })
        .collect();
    let ico = std::fs::File::create(icon_dir.join("backspin.ico")).expect("create the .ico");
    IcoEncoder::new(ico).encode_images(&frames).expect("write the .ico");
    render(&master, 64).save(icon_dir.join("backspin-64.png")).expect("write the window icon");
    let preview = workspace.join("tmp/app-icon/preview.png");
    write_preview(&master, &preview);
    println!("wrote {} and {}", icon_dir.display(), preview.display());
}

#[expect(clippy::panic, reason = "a dev tool: a missing or broken master ends the run naming it")]
fn parse(path: &Path) -> resvg::usvg::Tree {
    let data =
        std::fs::read(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default())
        .unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

#[expect(clippy::cast_precision_loss, reason = "icon sizes stay at 256 px and below")]
fn render(tree: &resvg::usvg::Tree, size: u32) -> RgbaImage {
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = size as f32 / width.max(height);
    let offset = |side: f32| (size as f32 - side * scale) / 2.0;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale)
        .post_translate(offset(width), offset(height));
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).expect("icon size is positive");
    resvg::render(tree, transform, &mut pixmap.as_mut());
    let mut image = RgbaImage::new(size, size);
    for (pixel, source) in image.pixels_mut().zip(pixmap.pixels()) {
        let color = source.demultiply();
        *pixel = Rgba([color.red(), color.green(), color.blue(), color.alpha()]);
    }
    image
}

/// One band per background: every size 1:1, then the small sizes magnified.
fn write_preview(master: &resvg::usvg::Tree, path: &Path) {
    let band = 256 + 2 * GAP;
    let width = GAP
        + PREVIEW_SIZES.iter().map(|size| size + GAP).sum::<u32>()
        + MAGNIFIED.iter().map(|(size, factor)| size * factor + GAP).sum::<u32>();
    let bands = u32::try_from(BACKGROUNDS.len()).expect("two backgrounds");
    let mut sheet = RgbaImage::new(width, band * bands);
    for (index, background) in (0_u32..).zip(BACKGROUNDS) {
        let top = index * band;
        for y in top..top + band {
            for x in 0..width {
                sheet.put_pixel(x, y, Rgba([background[0], background[1], background[2], 255]));
            }
        }
        let mut x = GAP;
        for size in PREVIEW_SIZES {
            let at = top + GAP + (256 - size) / 2;
            imageops::overlay(&mut sheet, &render(master, size), i64::from(x), i64::from(at));
            x += size + GAP;
        }
        for (size, factor) in MAGNIFIED {
            let big = imageops::resize(
                &render(master, size),
                size * factor,
                size * factor,
                imageops::FilterType::Nearest,
            );
            let at = top + GAP + (256 - size * factor) / 2;
            imageops::overlay(&mut sheet, &big, i64::from(x), i64::from(at));
            x += size * factor + GAP;
        }
    }
    std::fs::create_dir_all(path.parent().expect("preview path has a folder"))
        .expect("create the preview folder");
    sheet.save(path).expect("write the preview");
}

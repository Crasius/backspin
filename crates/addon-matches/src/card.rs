//! The title of a play of the game: the champion's art over the whole picture, with the words on
//! it. Without an art the ground is plain.

use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use resvg::{tiny_skia, usvg};

const INTER: &[u8] = include_bytes!("../../ui-theme/assets/fonts/Inter-Variable.ttf");
/// The app's mark without the lines around its drawing.
const MARK: &str = include_str!("../../../assets/icon/backspin.svg");
/// GitHub's mark, beside where the app is.
const GITHUB: &str = include_str!("../assets/github.svg");
/// The height the drawing is made in; its width follows the video's shape.
const HEIGHT: f32 = 720.0;

/// What a title says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    /// The champion's art, a JPEG, or a PNG that fills the title as it is: a map's picture or
    /// a Deadlock hero's.
    pub art: Option<PathBuf>,
    /// The emblem of the side the user played on, a PNG.
    pub emblem: Option<PathBuf>,
    /// Who played: "Mid Player".
    pub name: String,
    /// `name` is the player's account, which the user may not want to show.
    pub is_account: bool,
    /// Where: "LAN, ARAM: Mayhem".
    pub place: String,
    /// "Victorious Kog'Maw 22/14/15".
    pub title: String,
    /// Why it was chosen: "Quadra kill", "1 kill and 3 assists".
    pub run: String,
}

impl Card {
    /// The title's rows for a video of `width` by `height`, premultiplied RGBA.
    pub fn pixels(&self, width: u32, height: u32) -> Option<Vec<u8>> {
        let mut options = usvg::Options::default();
        let fonts = Arc::make_mut(&mut options.fontdb);
        fonts.load_font_data(INTER.to_vec());
        // The words name no font: they take this one by the name its file gives.
        let name = fonts.faces().next().and_then(|face| Some(face.families.first()?.0.clone()));
        options.font_family = name?;
        #[expect(clippy::cast_precision_loss, reason = "a video's sides")]
        let (across, down) = (width as f32, height as f32);
        let tree = usvg::Tree::from_str(&self.drawing(across / down * HEIGHT), &options);
        let tree = tree.inspect_err(|error| tracing::warn!("The title: {error}")).ok()?;
        let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
        let fit = tiny_skia::Transform::from_scale(down / HEIGHT, down / HEIGHT);
        resvg::render(&tree, fit, &mut pixmap.as_mut());
        Some(pixmap.take())
    }

    fn drawing(&self, width: f32) -> String {
        // Without a name the place starts the line.
        let gap = if self.name.is_empty() { 0 } else { 10 };
        let image = |file: &Option<PathBuf>, kind: &str, place: String| {
            let bytes = std::fs::read(file.as_ref()?).ok()?;
            let bytes = BASE64.encode(bytes);
            Some(format!(r#"<image {place} href="data:image/{kind};base64,{bytes}"/>"#))
        };
        let is_whole = self.art.as_ref().is_some_and(|art| art.extension() == Some("png".as_ref()));
        // The champion stands in the art's middle; the words need the left side.
        let (from, kind) = if is_whole { (0.0, "png") } else { (width * 0.2, "jpeg") };
        let place = format!(
            r#"x="{from}" y="0" width="{width}" height="720" preserveAspectRatio="xMidYMid slice""#
        );
        let art = image(&self.art, kind, place);
        // Large where there is no map to see.
        let place = if art.is_some() {
            format!(r#"x="{}" y="48" width="120" height="120""#, width - 176.0)
        } else {
            format!(r#"x="{}" y="180" width="360" height="360""#, width - 460.0)
        };
        let emblem = image(&self.emblem, "png", place);
        let mark = MARK.replacen("<svg ", r#"<svg x="64" y="56" width="44" height="44" "#, 1);
        let github = GITHUB.replacen("<svg ", r#"<svg x="276" y="64" width="28" height="28" "#, 1);
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} 720">
            <defs><linearGradient id="shade">
                <stop offset="0.2" stop-color="#0E0E10"/>
                <stop offset="0.75" stop-color="#0E0E10" stop-opacity="0"/>
            </linearGradient></defs>
            <rect width="{width}" height="720" fill="#0E0E10"/>
            {art}
            <rect width="{width}" height="720" fill="url(#shade)"/>
            {emblem}
            {mark}
            <text x="122" y="88" font-size="28" font-weight="700" fill="#fff">Backspin</text>
            {github}
            <text x="314" y="86" font-size="22" font-weight="500" fill="#C9C9CF">Crasius/backspin</text>
            <g transform="translate(60 0) skewX(-8)" font-weight="900" font-size="128"
                letter-spacing="-5" fill="#fff">
                <text x="52" y="352">PLAY OF</text>
                <text x="52" y="468">THE GAME</text>
            </g>
            <text x="68" y="560" font-size="40" font-weight="800" fill="#F97316">{run}</text>
            <text x="68" y="612" fill="#fff"><tspan font-size="36" font-weight="700">{name}</tspan>
                <tspan dx="{gap}" font-size="24" fill="#C9C9CF">{place}</tspan></text>
            <text x="68" y="654" font-size="26" font-weight="500" fill="#C9C9CF">{title}</text>
            </svg>"##,
            art = art.unwrap_or_default(),
            emblem = emblem.unwrap_or_default(),
            run = plain(&self.run),
            title = plain(&self.title),
            name = plain(&self.name),
            place = plain(&self.place),
        )
    }
}

/// `text` without what the drawing's format would read as its own.
fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_covers_the_whole_picture_and_says_its_words() {
        let card = |title: &str| Card {
            title: title.to_owned(),
            run: "Quadra kill".to_owned(),
            ..Card::default()
        };
        let drawn = card("Kog'Maw <22> & 14/15").pixels(640, 360).unwrap();
        assert_eq!(drawn.len(), 640 * 360 * 4);
        assert!(
            drawn.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255),
            "no clip shows through"
        );
        let light =
            |pixels: &[u8]| pixels.as_chunks::<4>().0.iter().filter(|pixel| pixel[1] > 200).count();
        assert!(light(&drawn) > 2_000, "the words: {}", light(&drawn));
        assert_ne!(card("Azir 12/18/32").pixels(640, 360).unwrap(), drawn);
    }

    /// Writes the title over a real champion's art, to look at.
    #[test]
    #[ignore = "needs BSP_ART, a champion's art, and BSP_SHOTS, a folder"]
    fn a_title_to_look_at() {
        let path = |name| PathBuf::from(std::env::var_os(name).unwrap());
        for (width, height) in [(2560, 1440), (1440, 1080)] {
            let card = Card {
                is_account: true,
                art: Some(path("BSP_ART")),
                emblem: None,
                name: "Backspin Player".to_owned(),
                place: "LAN, ARAM: Mayhem".to_owned(),
                title: "Victorious Kog'Maw 22/14/15".to_owned(),
                run: "Quadra kill".to_owned(),
            };
            let size = tiny_skia::IntSize::from_wh(width, height).unwrap();
            let pixels = card.pixels(width, height).unwrap();
            let pixmap = tiny_skia::Pixmap::from_vec(pixels, size).unwrap();
            pixmap.save_png(path("BSP_SHOTS").join(format!("card-{width}.png"))).unwrap();
        }
    }
}

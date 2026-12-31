//! The menu's icons: the app's own SVGs (`assets/ui-icons/`), which `crate::platform`
//! draws with `Direct2D`'s SVG renderer at exactly their pixel size. The recorder links no
//! resvg (rule `rust`, RL006: no rendering crate of the UI in the recorder).
//!
//! `Direct2D` draws no `mask` element (Microsoft's "SVG Support": unsupported elements are
//! ignored), and the set cuts its holes with masks. Every mask of the set has one shape
//! (`assets/ui-icons/build.py`, `masked`): a white 24 by 24 square with black cut-outs, applied
//! to one group at the top of the drawing, and an optional base drawn after the group. So the
//! drawing is split into its body, its cut-outs and its base ([`IconParts`]); each is drawn as a
//! document of its own, and [`compose`] puts the coverages together: the body without the
//! cut-outs, the base over it.

use backspin_contract::group::Known;

use crate::tray::MenuIcon;

/// The grid every icon is drawn on.
const GRID: &str = "0 0 24 24";

/// An icon's drawing split for a renderer without masks (module doc), each part the content of
/// an `svg` element on the 24 by 24 grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconParts {
    pub body: String,
    /// The black shapes of the mask, made white: what is cut out of the body.
    pub cuts: Option<String>,
    /// Drawn after the masked group, over it.
    pub base: Option<String>,
}

impl IconParts {
    /// The parts of `icon`.
    pub fn of(icon: MenuIcon) -> Self {
        let svg = String::from_utf8_lossy(svg(icon));
        Self::split(&svg)
    }

    /// The parts of an SVG of the set; a drawing without the set's mask shape is all body.
    pub fn split(svg: &str) -> Self {
        let inner = svg
            .find('>')
            .zip(svg.rfind("</svg>"))
            .and_then(|(start, end)| svg.get(start + 1..end))
            .unwrap_or_default();
        Self::masked(inner).unwrap_or_else(|| {
            if inner.contains("<mask") {
                tracing::warn!("a menu icon's mask has not the set's shape; its cut-outs are lost");
            }
            Self { body: inner.to_owned(), cuts: None, base: None }
        })
    }

    /// `<defs><mask …><rect …/>CUTS</mask></defs><g mask="…">BODY</g>BASE`.
    fn masked(inner: &str) -> Option<Self> {
        let rest = inner.strip_prefix("<defs><mask ")?;
        let rest = &rest[rest.find('>')? + 1..];
        let rest = rest.strip_prefix(r##"<rect width="24" height="24" fill="#fff"/>"##)?;
        let (cuts, rest) = rest.split_once("</mask></defs>")?;
        let rest = rest.strip_prefix("<g mask=")?;
        let rest = &rest[rest.find('>')? + 1..];
        let end = group_end(rest)?;
        let (body, base) = (&rest[..end], &rest[end + "</g>".len()..]);
        Some(Self {
            body: body.to_owned(),
            cuts: Some(cuts.replace("#000", "#fff")),
            base: (!base.is_empty()).then(|| base.to_owned()),
        })
    }
}

/// Where the group whose content starts `text` ends: the `</g>` that closes it.
fn group_end(text: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with("</g>") {
            if depth == 0 {
                return Some(at);
            }
            depth -= 1;
        } else if rest.starts_with("<g ") || rest.starts_with("<g>") {
            depth += 1;
        }
        at += rest.chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// `content` as a document `side` pixels square, white on the 24 by 24 grid.
pub fn document(content: &str, side: u16) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{GRID}" width="{side}" height="{side}" fill="#fff">{content}</svg>"##
    )
}

/// The icon's coverage from its parts' coverages (module doc): the body without the cut-outs,
/// the base over it; one byte per pixel each.
pub fn compose(body: &[u8], cuts: Option<&[u8]>, base: Option<&[u8]>) -> Vec<u8> {
    let times =
        |a: u8, b: u8| u8::try_from((u16::from(a) * u16::from(b) + 127) / 255).unwrap_or(u8::MAX);
    body.iter()
        .enumerate()
        .map(|(at, &body)| {
            let cut = cuts.and_then(|cuts| cuts.get(at)).copied().unwrap_or(0);
            let kept = times(body, u8::MAX - cut);
            let base = base.and_then(|base| base.get(at)).copied().unwrap_or(0);
            base.saturating_add(times(kept, u8::MAX - base))
        })
        .collect()
}

/// The SVG of `icon`.
fn svg(icon: MenuIcon) -> &'static [u8] {
    match icon {
        MenuIcon::Open => include_bytes!("../../../../../assets/ui-icons/arrow_square_out.svg"),
        MenuIcon::Save => include_bytes!("../../../../../assets/ui-icons/floppy_disk.svg"),
        MenuIcon::Replay => include_bytes!("../../../../../assets/ui-icons/replay.svg"),
        MenuIcon::Record => include_bytes!("../../../../../assets/ui-icons/record.svg"),
        MenuIcon::Prohibit => include_bytes!("../../../../../assets/ui-icons/prohibit.svg"),
        MenuIcon::Added => include_bytes!("../../../../../assets/ui-icons/lightning.svg"),
        MenuIcon::Group(known) => group(known),
        MenuIcon::More => include_bytes!("../../../../../assets/ui-icons/dots_three.svg"),
        MenuIcon::Opens => include_bytes!("../../../../../assets/ui-icons/caret_right.svg"),
        MenuIcon::Back => include_bytes!("../../../../../assets/ui-icons/arrow_left.svg"),
        MenuIcon::Quit => include_bytes!("../../../../../assets/ui-icons/x.svg"),
    }
}

/// The SVG of a group: `bsp_groups::icon`'s for one Backspin knows, a folder for an add-on's own.
fn group(known: Option<Known>) -> &'static [u8] {
    match known {
        Some(Known::Share) => {
            include_bytes!("../../../../../assets/ui-icons/arrow_square_out.svg")
        }
        Some(Known::Make) => include_bytes!("../../../../../assets/ui-icons/film_strip.svg"),
        Some(Known::About) => include_bytes!("../../../../../assets/ui-icons/info.svg"),
        Some(Known::Uploads) => include_bytes!("../../../../../assets/ui-icons/cloud.svg"),
        Some(Known::Export) => include_bytes!("../../../../../assets/ui-icons/export.svg"),
        Some(Known::Matches) => include_bytes!("../../../../../assets/ui-icons/trophy.svg"),
        Some(Known::Organise) | None => {
            include_bytes!("../../../../../assets/ui-icons/folder_simple.svg")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_masked_drawing_splits_into_body_cuts_and_base() {
        let floppy = IconParts::of(MenuIcon::Save);
        assert!(floppy.body.starts_with("<path d=\"M3 5a2"), "{floppy:?}");
        let cuts = floppy.cuts.unwrap();
        assert_eq!(cuts.matches("<rect").count(), 2, "{cuts}");
        assert!(!cuts.contains("#000") && cuts.contains("#fff"));
        assert_eq!(floppy.base, None);
        let with_base = r##"<svg viewBox="0 0 24 24"><defs><mask id="m3" x="0"><rect width="24" height="24" fill="#fff"/><circle r="4" fill="#000"/></mask></defs><g mask="url(#m3)"><g transform="x"><path d="a"/></g></g><circle r="2"/></svg>"##;
        let parts = IconParts::split(with_base);
        assert_eq!(
            parts.body, r#"<g transform="x"><path d="a"/></g>"#,
            "the nested group stays whole"
        );
        assert_eq!(parts.cuts.as_deref(), Some(r##"<circle r="4" fill="#fff"/>"##));
        assert_eq!(parts.base.as_deref(), Some(r#"<circle r="2"/>"#));
    }

    #[test]
    fn a_drawing_without_a_mask_is_all_body() {
        let record = IconParts::of(MenuIcon::Record);
        assert_eq!(
            record,
            IconParts {
                body: r#"<circle cx="12" cy="12" r="8"/>"#.to_owned(),
                cuts: None,
                base: None
            }
        );
    }

    #[test]
    fn the_cuts_clear_the_body_and_the_base_covers_both() {
        let body = [255, 255, 128, 0];
        let cuts = [0, 255, 0, 0];
        let base = [0, 0, 0, 255];
        assert_eq!(compose(&body, Some(&cuts), Some(&base)), [255, 0, 128, 255]);
        assert_eq!(compose(&body, None, None), body);
    }
}

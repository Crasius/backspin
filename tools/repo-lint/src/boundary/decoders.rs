//! RL020 software-decoder: every video frame is decoded by the graphics card through its
//! vendor's SDK, never on the CPU, not as a fallback and not in tests. Two checks keep a CPU
//! decoder out:
//!
//! - **What ships links none.** No package in the closure of the base ([`BASE_ROOTS`], read from
//!   the base's graph as RL019 reads it) or of an add-on's program (every member named
//!   `addon-*`, read from the add-ons' own graph) is a video decoder crate ([`DECODER_CRATES`],
//!   or a crate of a [`DECODER_FAMILIES`] prefix: their `-sys` and helper crates). The finding
//!   names the chain from the program to the package, so one that arrives only as a transitive
//!   dependency is caught too.
//! - **No code asks Windows for one.** Code under `crates/`, shipped and test alike, never names
//!   [`MF_DECODERS`], the category by which Media Foundation lists its decoder transforms, which
//!   decode on the CPU where the GPU does not take the stream.
//!
//! Not waivable: the lists are the registry, and a change to them is a reviewed change of its
//! own. AAC (symphonia) and JPEG (the Windows Imaging Component) are no video and stay;
//! `tools/detect-eval` runs `ffmpeg` as a program of its own and ships nowhere.

use super::base::{ADDON_PREFIX, BASE_ROOTS};
use super::links::Links;
use crate::finding::{Finding, Rule};
use crate::repo::Crate;
use crate::tree::Source;

/// Video decoder crates: AV1 (rav1d, dav1d's bindings), H.264 (`OpenH264`'s bindings), HEVC
/// (libde265's bindings) and the `FFmpeg` bindings.
pub const DECODER_CRATES: &[&str] = &[
    "rav1d",
    "dav1d",
    "openh264",
    "libde265",
    "ffmpeg-next",
    "ffmpeg-the-third",
    "rsmpeg",
    "rusty_ffmpeg",
    "ac-ffmpeg",
];
/// Name prefixes of the decoders' own `-sys` and helper crates (`ffmpeg-sys-next`,
/// `dav1d-sys`, `openh264-sys2`, ...).
pub const DECODER_FAMILIES: &[&str] =
    &["rav1d-", "dav1d-", "openh264-", "libde265-", "ffmpeg-sys", "ffmpeg-next-"];
/// Media Foundation's category of video decoder transforms (`MFTEnumEx`).
pub const MF_DECODERS: &str = "MFT_CATEGORY_VIDEO_DECODER";

/// Whether the package `name` decodes video on the CPU.
pub fn is_decoder(name: &str) -> bool {
    DECODER_CRATES.contains(&name) || DECODER_FAMILIES.iter().any(|family| name.starts_with(family))
}

/// The members whose binaries are add-ons' programs.
pub fn addon_roots(crates: &[Crate]) -> Vec<&str> {
    crates
        .iter()
        .map(|krate| krate.name.as_str())
        .filter(|name| name.starts_with(ADDON_PREFIX))
        .collect()
}

/// RL020 on what the programs link: the base's binaries on `base`, the add-ons' on `addons`.
pub fn check_links(crates: &[Crate], base: &Links, addons: &Links) -> Vec<Finding> {
    let programs = BASE_ROOTS
        .iter()
        .map(|root| (*root, base))
        .chain(addon_roots(crates).into_iter().map(|root| (root, addons)));
    let mut findings = Vec::new();
    for (root, links) in programs {
        let Some(krate) = crates.iter().find(|krate| krate.name == root) else { continue };
        for linked in links.linked_by(root).into_iter().filter(|linked| is_decoder(&linked.name)) {
            findings.push(Finding::file(
                Rule::SoftwareDecoder,
                &format!("{}/Cargo.toml", krate.dir),
                format!(
                    "{root} links {}; {} decodes video on the CPU. Every video frame is decoded \
                     by the graphics card through its vendor's SDK (bsp-decode), and a clip it \
                     cannot decode is refused with the reason",
                    linked.chain.join(" -> "),
                    linked.name
                ),
            ));
        }
    }
    findings
}

/// RL020 in one file: [`MF_DECODERS`] as a code token under `crates/`.
pub fn check_source(path: &str, source: &Source) -> Vec<Finding> {
    if !super::anticheat::is_crate_path(path) {
        return Vec::new();
    }
    source
        .tokens
        .iter()
        .filter(|token| token.text == MF_DECODERS)
        .map(|token| {
            Finding::at(
                Rule::SoftwareDecoder,
                path,
                token.line,
                format!(
                    "{MF_DECODERS} lists Media Foundation's video decoders, which decode on the \
                     CPU where the GPU does not take a stream; decode through bsp-decode on the \
                     GPU's own SDK"
                ),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str) -> Crate {
        Crate {
            name: name.to_owned(),
            dir: format!("crates/{name}"),
            dependencies: Vec::new(),
            roots: Vec::new(),
        }
    }

    fn members() -> Vec<Crate> {
        [
            "bsp-app",
            "bsp-recorder",
            "bsp-media",
            "bsp-decode",
            "addon-backspin-cloud",
            "addon-cloud-s3",
            "addon-share",
        ]
        .into_iter()
        .map(member)
        .collect()
    }

    /// Today's shape: the base and the add-ons decode through bsp-decode, AAC through symphonia.
    const BASE: &[(&str, &[&str])] = &[
        ("bsp-app", &["bsp-decode", "bsp-media"]),
        ("bsp-recorder", &["bsp-media"]),
        ("bsp-decode", &["bsp-media"]),
        ("bsp-media", &["symphonia"]),
        ("symphonia", &[]),
    ];
    const ADDONS: &[(&str, &[&str])] = &[
        ("addon-backspin-cloud", &["bsp-decode"]),
        ("addon-cloud-s3", &["bsp-decode"]),
        ("addon-share", &["bsp-decode"]),
        ("bsp-decode", &["bsp-media"]),
        ("bsp-media", &["symphonia"]),
        ("symphonia", &[]),
    ];

    /// `graph` with `from` also linking `named`, which links `below`.
    fn with(
        graph: &[(&'static str, &'static [&'static str])],
        from: &str,
        named: &'static str,
        below: &'static [&'static str],
    ) -> Links {
        let mut graph = graph.to_vec();
        graph.push((named, below));
        for &leaf in below {
            graph.push((leaf, &[]));
        }
        let edges = graph.iter_mut().find(|(name, _)| *name == from).unwrap();
        let mut linked = edges.1.to_vec();
        linked.push(named);
        edges.1 = Vec::leak(linked);
        Links::of(&graph)
    }

    fn found(base: &Links, addons: &Links) -> Vec<(String, String)> {
        check_links(&members(), base, addons)
            .into_iter()
            .map(|finding| {
                assert_eq!(finding.rule, Rule::SoftwareDecoder);
                let chain = finding.message.split("; ").next().unwrap_or_default().to_owned();
                (finding.path, chain)
            })
            .collect()
    }

    #[test]
    fn todays_programs_link_no_video_decoder() {
        assert_eq!(found(&Links::of(BASE), &Links::of(ADDONS)), Vec::new());
    }

    #[test]
    fn a_decoder_crate_in_the_base_or_an_add_on_is_named_with_its_chain() {
        let addons = Links::of(ADDONS);
        let base = with(BASE, "bsp-media", "rav1d", &["nasm-rs"]);
        assert_eq!(
            found(&base, &addons),
            [
                (
                    "crates/bsp-app/Cargo.toml".to_owned(),
                    "bsp-app links bsp-app -> bsp-media -> rav1d".to_owned()
                ),
                (
                    "crates/bsp-recorder/Cargo.toml".to_owned(),
                    "bsp-recorder links bsp-recorder -> bsp-media -> rav1d".to_owned()
                ),
            ]
        );
        let addons = with(ADDONS, "addon-share", "ffmpeg-next", &["ffmpeg-sys-next"]);
        assert_eq!(
            found(&Links::of(BASE), &addons),
            [
                (
                    "crates/addon-share/Cargo.toml".to_owned(),
                    "addon-share links addon-share -> ffmpeg-next".to_owned()
                ),
                (
                    "crates/addon-share/Cargo.toml".to_owned(),
                    "addon-share links addon-share -> ffmpeg-next -> ffmpeg-sys-next".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn the_decoder_crates_and_their_families_match_and_neighbours_do_not() {
        for name in [
            "rav1d",
            "dav1d",
            "dav1d-sys",
            "openh264",
            "openh264-sys2",
            "libde265",
            "ffmpeg-next",
            "ffmpeg-sys",
            "ffmpeg-sys-next",
            "ffmpeg-sys-the-third",
            "ffmpeg-the-third",
            "rsmpeg",
            "rusty_ffmpeg",
            "ac-ffmpeg",
        ] {
            assert!(is_decoder(name), "{name}");
        }
        for name in ["symphonia", "bsp-decode", "bsp-media", "image", "jpeg-decoder", "av1-grain"] {
            assert!(!is_decoder(name), "{name}");
        }
    }

    #[test]
    fn the_add_ons_are_the_addon_members() {
        let addons = ["addon-backspin-cloud", "addon-cloud-s3", "addon-share"];
        assert_eq!(addon_roots(&members()), addons);
    }

    fn lines_of(path: &str, text: &str) -> Vec<usize> {
        check_source(path, &Source::parse(text.to_owned()))
            .into_iter()
            .filter_map(|finding| finding.line)
            .collect()
    }

    #[test]
    fn media_foundation_s_decoder_category_is_named_in_code_and_not_in_text() {
        let text = "use windows::Win32::Media::MediaFoundation::{MFTEnumEx, MFT_CATEGORY_VIDEO_DECODER};\n\
            // MFT_CATEGORY_VIDEO_DECODER is described here only\n\
            let name = \"MFT_CATEGORY_VIDEO_DECODER\";\n\
            let found = unsafe { MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, flags, None, None) };\n\
            let encoders = MFT_CATEGORY_AUDIO_ENCODER;\n";
        assert_eq!(lines_of("crates/bsp-media/src/platform/mf.rs", text), [1, 4]);
        assert_eq!(lines_of("crates/bsp-media/tests/media/mf.rs", text), [1, 4], "tests too");
        assert_eq!(lines_of("tools/detect-eval/src/main.rs", text), Vec::<usize>::new());
    }
}

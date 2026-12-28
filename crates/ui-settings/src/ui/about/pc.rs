//! About's groups on this PC: its parts on the left, and on the right what is recommended for
//! it, each value with the part it follows from (`crate::page::encoder::recommended`). They answer
//! where the "Recommended" beside a setting comes from. A part nobody could read has no row, and
//! nothing is recommended before the recorder named the graphics card.
//!
//! Those rows only tell: the values themselves are chosen on Recording and in the setup. Under them
//! [`APP`] says what the clips take, with a button to Storage, and holds the start with Windows.

use bsp_i18n::{Text, t, text};
use bsp_model::control::codec_test::CodecVerdict;
use bsp_model::settings::BufferStorage;

use crate::logic::lists::size_words;
use crate::page::encoder::{CodecTest, codec_test, recommended};
use crate::page::{Page, SettingsPage};
use crate::ui::bind::setup::pc::disk_words;
use crate::ui::table::{GroupDef, RowDef, RowId, Words};

/// A row of the two groups (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pc {
    Processor,
    Card,
    Memory,
    Screen,
    Disk,
    Codec,
    Picture,
    Buffer,
    /// What the clips take, and the way to Storage.
    Clips,
    /// General's start with Windows once more.
    Start,
}

pub(crate) const PARTS: GroupDef = GroupDef {
    page: Page::About,
    line: 0,
    right: false,
    title: text!("group.pc"),
    head: None,
    rows: &[
        part(Pc::Processor, text!("setup.processor"), |page| value(page, Pc::Processor)),
        part(Pc::Card, text!("setup.card"), |page| value(page, Pc::Card)),
        part(Pc::Memory, text!("setup.ram"), |page| value(page, Pc::Memory)),
        part(Pc::Screen, text!("setup.monitor"), |page| value(page, Pc::Screen)),
        part(Pc::Disk, text!("setup.disk"), |page| value(page, Pc::Disk)),
    ],
    section: None,
    per_game: false,
};

pub(crate) const ADVICE: GroupDef = GroupDef {
    right: true,
    title: text!("group.advice"),
    rows: &[
        advice(Pc::Codec, |page| t!("pc.codec", codec = recommended::of(page).codec.label())),
        advice(Pc::Picture, |page| {
            let wanted = recommended::of(page);
            let (height, fps) = (recommended::height(page), wanted.preset.frame_rate);
            t!("pc.picture", height, fps, bitrate = wanted.bitrate().to_string())
        }),
        advice(Pc::Buffer, |page| {
            let is_ram = recommended::of(page).storage == BufferStorage::Memory;
            t!("pc.buffer", place = if is_ram { "RAM" } else { "SSD" })
        }),
    ],
    ..PARTS
};

/// The clips' place and the start with Windows, at hand beside the PC they depend on.
pub(crate) const APP: GroupDef = GroupDef {
    line: 1,
    title: text!("group.app"),
    rows: &[
        RowDef {
            id: RowId::Pc(Pc::Clips),
            label: Words::Fixed(text!("pc.clips")),
            hint: Some(Words::Of(clips)),
            also: None,
        },
        RowDef {
            id: RowId::Pc(Pc::Start),
            label: Words::Fixed(text!("row.start_with_windows")),
            hint: Some(Words::Fixed(text!("row.start_with_windows_hint"))),
            also: None,
        },
    ],
    ..PARTS
};

const fn part(row: Pc, label: Text, value: fn(&SettingsPage) -> String) -> RowDef {
    RowDef {
        id: RowId::Pc(row),
        label: Words::Fixed(label),
        hint: Some(Words::Of(value)),
        also: Some(text!("pc.parts_also")),
    }
}

const fn advice(row: Pc, label: fn(&SettingsPage) -> String) -> RowDef {
    let why: fn(&SettingsPage) -> String = match row {
        Pc::Codec => why_codec,
        Pc::Picture => |_| t!("pc.why_picture", most = recommended::MOST.to_string()),
        _ => why_buffer,
    };
    RowDef {
        id: RowId::Pc(row),
        label: Words::Of(label),
        hint: Some(Words::Of(why)),
        also: Some(text!("pc.advice_also")),
    }
}

/// Whether what `row` tells is known (module doc).
pub(crate) fn is_known(page: &SettingsPage, row: Pc) -> bool {
    match row {
        Pc::Codec | Pc::Picture => recommended::codec(page).is_some(),
        Pc::Buffer => recommended::codec(page).is_some() && page.ssd.is_known(),
        Pc::Clips | Pc::Start => true,
        part => known(page, part).is_some(),
    }
}

/// What `part` of this PC is; `None` where nobody could read it.
fn known(page: &SettingsPage, part: Pc) -> Option<String> {
    match part {
        Pc::Processor => recommended::machine(page).processor.clone(),
        Pc::Card => recommended::card_words(page),
        Pc::Memory => {
            let memory = memory(page)?;
            Some(match recommended::machine(page).memory_mhz {
                Some(mhz) => t!("pc.memory", memory, mhz),
                None => memory,
            })
        }
        Pc::Screen => Some(recommended::screen_words(page)),
        Pc::Disk => page.ssd.disk().map(disk_words),
        _ => None,
    }
}

fn value(page: &SettingsPage, part: Pc) -> String {
    known(page, part).unwrap_or_default()
}

/// "32 GB".
fn memory(page: &SettingsPage) -> Option<String> {
    recommended::machine(page).memory.map(|bytes| t!("setup.memory", gb = bytes >> 30))
}

/// "56 GB used. 612 GB free on this drive. V:\Backspin": the folder last, as a long one is cut.
fn clips(page: &SettingsPage) -> String {
    let folder = page.paths.clips_dir();
    let (free, shown) = (page.free.words(folder), folder.display().to_string());
    match page.usage() {
        Some(usage) => t!("pc.clips_use", folder = shown, used = size_words(usage.all), free),
        None => t!("pc.clips_free", folder = shown, free),
    }
}

fn why_codec(page: &SettingsPage) -> String {
    let is_tested = codec_test(page, recommended::of(page).codec);
    if is_tested == CodecTest::Found(CodecVerdict::Works) {
        t!("pc.why_tested").to_owned()
    } else {
        t!("pc.why_offered").to_owned()
    }
}

fn why_buffer(page: &SettingsPage) -> String {
    let is_ram = recommended::of(page).storage == BufferStorage::Memory;
    match memory(page) {
        _ if !page.ssd.is_ssd() => t!("pc.why_no_ssd").to_owned(),
        Some(memory) if is_ram => t!("pc.why_ram", memory),
        Some(memory) => t!("pc.why_ssd", memory),
        None => t!("pc.why_ssd_only").to_owned(),
    }
}

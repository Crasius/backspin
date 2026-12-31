//! Workbench: ten pages, each an example for some words of the kit, a module each.
//! Each page is a component that keeps what the user did there.

mod board;
mod chat;
mod compare;
mod controller;
mod folders;
mod lists;
mod montage;
mod palette;
mod trim;
mod welcome;
mod wheel;

use backspin::prelude::*;

use board::ExportBoard;
use chat::Chat;
use compare::FrameCompare;
use controller::ControllerMapper;
use folders::ClipFolders;
use montage::MontageBuilder;
use palette::CommandPalette;
use trim::TrimPlan;
use welcome::Welcome;
use wheel::ColorWheel;

#[derive(Default)]
pub struct Workbench;

impl Addon for Workbench {
    fn setup(app: &mut Setup<Self>) {
        app.page("chat", "Chat", Chat::new).icon(Icon::USERS);
        app.page("wheel", "Colour", ColorWheel::new).icon(Icon::PALETTE);
        app.page("welcome", "Welcome", Welcome::new).icon(Icon::STAR);
        app.page("compare", "Compare", FrameCompare::new).icon(Icon::IMAGE);
        app.page("palette", "Commands", CommandPalette::new).icon(Icon::MAGNIFYING_GLASS);
        app.page("folders", "Folders", ClipFolders::new).icon(Icon::FOLDER_OPEN);
        app.page("board", "Export board", ExportBoard::new).icon(Icon::EXPORT);
        app.page("trim", "Trim plan", TrimPlan::new).icon(Icon::SCISSORS);
        app.page("controller", "Controller", ControllerMapper::new).icon(Icon::GAME_CONTROLLER);
        app.page("montage", "Montage", MontageBuilder::new).icon(Icon::FILM_STRIP);
    }
}

/// What stands at the top of a page: its name and what to try there.
fn page_intro(name: &str, hint: &str) -> View {
    column((title(name), small(hint).muted())).gap(2.0)
}

backspin::export!(Workbench);

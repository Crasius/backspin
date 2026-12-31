//! What stands over the app, in the frame the app draws around it, and a clip that plays.

use std::path::PathBuf;

use backspin_contract::clip::{ClipId, secs};
use backspin_contract::op::SheetKind;
use backspin_contract::place::{Contribution, Place};
use backspin_contract::view::{Kind, Live, LiveValue, Node, Played, PlayerPart, TextStyle};
use bsp_view::Forced;
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use ui_theme::test_support;

use super::{Author, Stand};

/// The window of a picture in which an add-on says `Harbor` over the app.
fn window(kind: SheetKind) -> Harness<'static, Stand> {
    let words = Kind::text("Harbor", TextStyle::Body).into();
    let view = Node { children: vec![words], ..Kind::Surface.into() };
    let [head, foot, previous, next] = [(); 4].map(|()| Node::default());
    let children = vec![head, view, foot, previous, next];
    let sheet = Node { children, ..Kind::Sheet(Box::default()).into() };
    let own = Contribution::new("sheet:1", Place::Sheet, "The next map");
    let mut stand = stand(&own, &sheet);
    stand.stands_over(Some(kind));
    shown(stand)
}

fn stand(own: &Contribution, node: &Node) -> Stand {
    let author = Author { id: "maps".into(), name: "Maps".into(), folder: PathBuf::new() };
    Stand::new(&author, (own, node), Forced::default())
}

fn shown(stand: Stand) -> Harness<'static, Stand> {
    let mut harness = Harness::builder()
        .with_size(vec2(1100.0, 720.0))
        .with_context_setup(|ctx| {
            test_support::install(ctx);
            ui_widgets::install(ctx);
        })
        .build_ui_state(|ui, stand: &mut Stand| stand.show(ui), stand);
    harness.run();
    harness
}

#[test]
fn a_dialog_and_a_stage_have_their_title_and_the_way_out() {
    for (kind, way_out) in [(SheetKind::Dialog, "Close"), (SheetKind::Stage, "Close (Esc)")] {
        let window = window(kind);
        window.get_by_label("The next map");
        window.get_by_label("Harbor");
        window.get_by_role_and_label(Role::Button, way_out);
    }
}

/// The app shows such a one without a title, at what the user clicked.
#[test]
fn a_popup_is_its_view_alone() {
    let window = window(SheetKind::Popup);
    window.get_by_label("Harbor");
    assert!(window.query_by_label("The next map").is_none());
    assert!(window.query_by_label("Close").is_none());
}

/// Nobody recorded it: the time that goes by plays it, under the controls it has in the app.
#[test]
fn a_clip_plays_without_a_film() {
    let own = Played { clip: ClipId(1), length: secs(30), ..Played::default() };
    let value = LiveValue::Player(Box::new(own));
    let part = |part| Kind::Player { clip: ClipId(1), key: "own".into(), part }.into();
    let children = [PlayerPart::Strip, PlayerPart::Controls].map(part).to_vec();
    let mut view = Node { children, ..Kind::Column.into() };
    view.look.lives = vec![Live { key: "own".into(), value, ..Live::default() }];
    let page = Contribution::new("page", Place::Page, "A page");
    let mut window = shown(stand(&page, &view));

    window.get_by_role_and_label(Role::Button, "Mute");
    window.get_by_label("0:00 / 0:30");
    window.get_by_role_and_label(Role::Button, "Play").click();
    // Four frames are a second.
    window.run_steps(7);
    window.get_by_label("0:01 / 0:30");
}

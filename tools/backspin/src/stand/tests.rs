//! What stands over the app, in the frame the app draws around it.

use std::path::PathBuf;

use backspin_contract::op::SheetKind;
use backspin_contract::place::{Contribution, Place};
use backspin_contract::view::{Kind, Node, TextStyle};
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
    let author = Author { id: "maps".into(), name: "Maps".into(), folder: PathBuf::new() };
    let own = Contribution::new("sheet:1", Place::Sheet, "The next map");
    let mut stand = Stand::new(&author, (&own, &sheet), Forced::default());
    stand.stands_over(Some(kind));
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

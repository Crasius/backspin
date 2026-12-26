//! The sheet that sends a clip to a phone ([`crate::phone`]): a QR code, what to do with it and how
//! far it is.

use std::time::Duration;

use bsp_addon_kit::view::Draw;
use egui::accesskit::Role;
use egui::{Color32, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use qrcodegen::QrCode;
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::dialog;

use crate::phone::{Offer, Stage};

/// The view's id in `addon.json`.
pub const VIEW: &str = "phone";
/// What the user has to know before they allow it.
const WINDOWS: &str = "If Windows asks, allow Backspin Matches on your network. Use this only on \
                       a network you trust: the video is not encrypted on its way.";
/// The points a side of the code with its white edge has.
const SIDE: f32 = 264.0;
/// The white edge a code needs, in its own squares.
const EDGE: i32 = 4;
/// How often the sheet looks how far the offer is (our own).
const REFRESH: Duration = Duration::from_millis(200);

/// Draws the sheet; whether the user closed it.
fn show(ui: &mut Ui, stage: &Stage) -> bool {
    egui::Frame::new()
        .inner_margin(dialog::padding())
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            dialog::title(ui, "Send to phone");
            match stage {
                Stage::Preparing(percent) => {
                    dialog::text(ui, &format!("Making a copy for the phone: {percent}%"));
                }
                Stage::Waiting(code) => {
                    dialog::text(
                        ui,
                        "Scan this with the phone's camera, on the same Wi-Fi network.",
                    );
                    draw_code(ui, code);
                    dialog::text(ui, WINDOWS);
                }
                Stage::Saved(code) => {
                    dialog::text(ui, "The phone has the whole video. You can close this.");
                    draw_code(ui, code);
                }
                Stage::Failed(sentence) => dialog::text(ui, sentence),
            }
            dialog::foot(ui, |ui| Button::secondary("Close").show(ui).clicked())
        })
        .inner
}

/// The code, black on white in both themes: a camera reads no other.
fn draw_code(ui: &mut Ui, code: &QrCode) {
    dialog::gap(ui);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), SIDE), Sense::hover());
    let whole = Rect::from_center_size(row.center(), vec2(SIDE, SIDE));
    let response = ui.interact(whole, ui.scope_id().with("code"), Sense::hover());
    let words = "QR code with the address of the video";
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, words));
    ui.painter().rect_filled(whole, 8.0, Color32::WHITE);
    let squares = u16::try_from(code.size() + 2 * EDGE).unwrap_or(u16::MAX);
    let square = SIDE / f32::from(squares);
    let place = |at: i32| square * f32::from(u16::try_from(at + EDGE).unwrap_or_default());
    for y in 0..code.size() {
        let mut x = 0;
        while x < code.size() {
            // The dark squares beside each other as one bar: no seams between them.
            let dark = (x..code.size()).take_while(|x| code.get_module(*x, y)).count();
            let end = x + i32::try_from(dark).unwrap_or_default();
            if dark > 0 {
                let from = whole.min + vec2(place(x), place(y));
                let to = whole.min + vec2(place(end), place(y + 1));
                ui.painter().rect_filled(
                    Rect::from_min_max(from, pos2(to.x, to.y)),
                    0.0,
                    Color32::BLACK,
                );
            }
            x = end + 1;
        }
    }
}

/// The sheet as a view's draw. It holds `offer`, which so ends with it; `close` hears the user's
/// Close once.
pub fn draw(offer: Offer, close: impl Fn() + Send + 'static) -> Draw {
    let mut is_closed = false;
    Box::new(move |ui, _anchor| {
        if show(ui, &offer.stage()) && !is_closed {
            is_closed = true;
            close();
        }
        ui.ctx().request_repaint_after(REFRESH);
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bsp_model::settings::Theme;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use qrcodegen::QrCodeEcc;
    use ui_theme::{test_support, theme};

    use super::*;

    fn harness(stage: Stage, tone: Theme) -> Harness<'static, bool> {
        let egui_theme = if tone == Theme::Light { egui::Theme::Light } else { egui::Theme::Dark };
        Harness::builder()
            .with_size(vec2(dialog::WIDE, 480.0))
            .with_theme(egui_theme)
            .with_context_setup(move |ctx| {
                test_support::install_with(ctx, tone);
                ui_widgets::install(ctx);
            })
            .build_ui_state(
                move |ui, is_closed: &mut bool| {
                    ui.painter().rect_filled(ui.max_rect(), 0, theme::palette(ui.ctx()).frame);
                    *is_closed |= show(ui, &stage);
                },
                false,
            )
    }

    #[test]
    fn the_sheet_shows_a_code_and_closes() {
        let address = "http://192.168.1.20:50123/00112233445566778899aabbccddeeff";
        let code = Arc::new(QrCode::encode_text(address, QrCodeEcc::Medium).unwrap());
        for (stage, tone, name) in [
            (Stage::Waiting(Arc::clone(&code)), Theme::Dark, "waiting"),
            (Stage::Saved(code), Theme::Light, "saved-light"),
        ] {
            let mut harness = harness(stage, tone);
            harness.run();
            harness.get_by_label("QR code with the address of the video");
            test_support::shots::save(&mut harness, &format!("matches-phone-{name}")).unwrap();
            harness.get_by_label("Close").click();
            harness.run();
            assert!(harness.state());
        }
    }

    #[test]
    fn it_says_how_far_the_copy_is_and_what_went_wrong() {
        let mut making = harness(Stage::Preparing(42), Theme::Dark);
        making.run();
        making.get_by_label("Making a copy for the phone: 42%");
        let mut failed =
            harness(Stage::Failed("This PC is in no home network.".into()), Theme::Dark);
        failed.run();
        failed.get_by_label("This PC is in no home network.");
    }
}

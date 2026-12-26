//! The language in use: the settings' choice, or for "Match system" the machine's
//! ([`super::Parts::language`]). [`follow`] is the one place that switches it, in every pass right
//! after the settings were read. Most words are said while a page draws and follow by themselves;
//! the few the app keeps are written again here, or by what keeps them where it can tell itself
//! (`words::rebuild`, the add-ons' links, the editor). Toasts keep the words they came with.

use bsp_i18n::set_language;
use egui::Context;

use super::{App, recodes};

/// Says everything in the settings' language from this pass on, `system` for "Match system".
pub(super) fn follow(app: &mut App, ctx: &Context) {
    let choice = app.settings.settings().general.language;
    if !set_language(choice.over(app.system_language)) {
        return;
    }
    app.stage.retitle();
    app.exports.retitle(&app.library);
    recodes::retitle(app);
    app.moves.retitle(&app.library);
    app.addons_kept.storage.say_again();
    // The settings' list of the library's clips holds their titles.
    app.usage_of = None;
    ctx.request_repaint();
}

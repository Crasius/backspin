//! What the theme keeps or names itself follows a switch of the language. One test: the language
//! is the whole process's, so it has a binary of its own.

#[cfg(test)]
mod tests {
    use bsp_i18n::{LANGUAGES, set_language};
    use ui_theme::keys;
    use ui_theme::theme::icons::Action;
    use ui_theme::toasts::{ToastAction, Toasts, WaysOut};

    #[test]
    fn a_standing_toast_the_actions_and_the_keys_follow_a_switch() {
        let mut toasts = Toasts::default();
        let ways = WaysOut::new(ToastAction::retry(egui::Id::unique("retry")));
        toasts.error(0.0, "The words of its moment.", ways);
        let said = || {
            let toast = toasts.standing().next().unwrap();
            [
                toast.text().to_owned(),
                toast.actions()[0].label().to_owned(),
                Action::SaveClip.label().to_owned(),
                keys::said("Ctrl+Shift+N").into_owned(),
            ]
        };
        let english = ["The words of its moment.", "Retry", "Save clip", "Ctrl+Shift+N"];
        assert_eq!(said(), english);
        set_language(&LANGUAGES[1]);
        let german =
            ["The words of its moment.", "Erneut versuchen", "Clip speichern", "Strg+Umschalt+N"];
        assert_eq!(said(), german);
        set_language(&LANGUAGES[0]);
        assert_eq!(said(), english);
    }
}

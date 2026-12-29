//! The examples of `README.md`; the first add-on there is what `backspin new` lays down.

mod asks {
    use backspin::prelude::*;

    #[derive(Default)]
    struct Discord;

    impl Addon for Discord {
        fn setup(app: &mut Setup<Self>) {
            app.may_reach("discord.com", "to send the clip");
            app.may(Permission::SendClips, "when you pick Send to Discord");
        }
    }
}

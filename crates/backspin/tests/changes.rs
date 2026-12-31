//! Changing what an add-on remembers, also while another handler waits.

use backspin::prelude::*;
use backspin::test::TestApp;

#[derive(Default)]
struct Counter {
    count: State<u32>,
    kept: Saved<Kept>,
}

#[data]
#[derive(Default)]
struct Kept {
    names: Vec<String>,
}

impl Addon for Counter {
    fn setup(app: &mut Setup<Self>) {
        app.command("Slowly", Self::slowly);
        app.command("At once", Self::at_once);
        app.command("Refused", Self::refused);
        app.command("Kept", Self::keep);
    }
}

impl Counter {
    async fn slowly(&self) -> Result {
        app::sleep(secs(3)).await?;
        self.count.update(|count| *count += 1);
        Ok(())
    }

    fn at_once(&self) {
        self.count.update(|count| *count += 10);
    }

    fn refused(&self) -> Result {
        self.count.try_update(|count| {
            *count = 99;
            Err(Error::new("No more counting"))
        })?;
        Ok(())
    }

    fn keep(&self) -> Result {
        let many = self.kept.try_update(|kept| {
            kept.names.push("one".to_owned());
            if kept.names.len() > 1 {
                bail!("{} is taken", kept.names[0]);
            }
            Ok(kept.names.len())
        })?;
        info(format!("{many} kept"));
        Ok(())
    }
}

#[test]
fn a_change_after_an_await_keeps_what_others_did_meanwhile() {
    let mut app = TestApp::<Counter>::new();
    app.pick("Slowly", []);
    app.pick("At once", []);
    app.passes(secs(3));
    assert_eq!(app.addon(|own| own.count.get()), 11);
}

#[test]
fn a_change_that_is_refused_leaves_the_value() {
    let mut app = TestApp::<Counter>::new();
    app.pick("At once", []);
    app.pick("Refused", []);
    assert_eq!(app.addon(|own| own.count.get()), 10);
    app.pick("Kept", []);
    app.pick("Kept", []);
    assert_eq!(app.saved::<Kept>("Kept").unwrap().names, ["one"]);
    assert_eq!(app.failed(), ["No more counting", "one is taken"]);
}

#[test]
#[should_panic(expected = "No more counting")]
fn a_test_can_ask_that_nothing_went_wrong() {
    let mut app = TestApp::<Counter>::new();
    app.assert_no_failure();
    app.pick("Refused", []);
    app.assert_no_failure();
}

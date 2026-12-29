//! Backspin's own add-ons in a real host, from the click to what the app is told. The modules come
//! from `cargo build --release --target wasm32-wasip1` in `addons/`; without them there is nothing
//! to run, so these tests run when asked for.

mod support;

use std::path::PathBuf;

use backspin_contract::clip::ClipId;
use backspin_contract::encode;
use backspin_contract::link::{About, Condition, FromHost, ToHost, Who};
use backspin_contract::op::Op;
use backspin_contract::package::Package;
use backspin_contract::place::{Content, Place as Where};
use bsp_host::Seams;
use bsp_wasm::Limits;
use support::{App, Place};

const CLIP: u128 = 0x0a1b_2c3d_4e5f_4a6b_8c7d_9e0f_1a2b_3c4d;

fn wasm(name: &str) -> Vec<u8> {
    let addons = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../addons");
    let file = addons.join("target/wasm32-wasip1/release").join(format!("{name}.wasm"));
    std::fs::read(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()))
}

fn id_at(package: &Package, place: &Where) -> String {
    let found = package.setup.contributions.iter().find(|own| own.place == *place);
    found.expect("it adds something there").id.clone()
}

fn ask(app: &App) -> (u64, Op) {
    app.until(|notice| match notice {
        FromHost::Ask { ask, op, .. } => Some((ask, op)),
        _ => None,
    })
}

#[test]
#[ignore = "needs the modules of addons/"]
fn a_clip_picked_for_discord_asks_the_user_and_tells_what_went_wrong() {
    let place = Place::new("discord");
    let package = place.package("discord", &wasm("discord"), None);
    place.clip(CLIP, include_str!("clip.json"), 5000);
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("discord", true);

    let about = About::Clips(vec![ClipId(CLIP)]);
    app.show(1, "discord", &id_at(&package, &Where::Card), about.clone());
    let (_, content) = app.shown(1);
    assert!(matches!(content, Content::Cards(cards) if cards.is_empty()));

    let (addon, contribution) = ("discord".to_owned(), id_at(&package, &Where::ClipMenu));
    let run = ToHost::Run { addon: addon.clone(), contribution, about };
    app.send(run.clone());
    // First the address, which goes to Windows' store and never to the add-on.
    let (secret, op) = ask(&app);
    assert!(matches!(op, Op::SetSecret { value: None, .. }), "{op:?}");
    let value = "https://discord.com/api/webhooks/1/x".to_owned();
    app.send(ToHost::SetSecret { addon, name: "webhook".to_owned(), value });
    app.answer(secret, encode(&()));
    let (sure, op) = ask(&app);
    assert!(matches!(op, Op::Confirm { .. }), "{op:?}");
    app.answer(sure, encode(&false));

    // The user said no, so nothing is sent; asked again it knows the address.
    app.send(run);
    let (sure, op) = ask(&app);
    assert!(matches!(op, Op::Confirm { .. }), "{op:?}");
    app.answer(sure, encode(&true));
    let text = app.until(|notice| match notice {
        FromHost::Failed { text, .. } => Some(text),
        _ => None,
    });
    assert!(!text.is_empty());

    app.send(ToHost::Hello { who: Who::App, contract: backspin_contract::CONTRACT });
    let state = app.state("discord", |own| own.condition == Condition::Working);
    assert_eq!(state.secrets, ["webhook"]);
    assert!(state.memory > 0);
}

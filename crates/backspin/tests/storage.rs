//! An add-on that keeps clips elsewhere, without the app.
#![expect(
    clippy::unused_self,
    clippy::unused_async_trait_impl,
    reason = "a method of an add-on takes `&self`, whether it needs it or not"
)]

use backspin::contract::op::Op;
use backspin::contract::storage::{StorageOp, Target};
use backspin::prelude::*;
use backspin::storage::{self, *};
use backspin::test::{TestApp, clip};

#[derive(Settings)]
struct Prefs {
    /// Folder
    path: String,
    /// User
    user: String,
    /// Password
    password: Secret,
}

#[derive(Default)]
struct Nas;

impl Addon for Nas {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.storage("NAS", Self::place);
        app.page("nas", "NAS", Self::page);
        app.may(Permission::Storage, "Copies your clips to the folder you pick");
        app.may(Permission::SendClips, "to copy them");
    }
}

impl Nas {
    fn place(&self) -> Option<Storage> {
        let prefs = settings::<Prefs>();
        let password = prefs.password.name();
        let folder = Folder { path: prefs.path, user: prefs.user, password };
        (!folder.path.is_empty()).then(|| Storage::new("NAS", folder))
    }

    fn page(&self) -> View {
        let state = storage::state();
        column((text(format!("{:?}", state.doing)), button("Pause").on_click(Self::pause)))
    }

    fn pause(&self) {
        storage::pause(true);
    }
}

#[test]
fn the_place_follows_the_settings_and_the_page_follows_the_copies() {
    let mut app = TestApp::<Nas>::new();
    assert!(app.setup().works_in_background);
    assert_eq!(app.storage(), None);

    app.settings(&Prefs { path: r"\\nas\clips".into(), ..Prefs::default() });
    let Some(Storage { target: Target::Folder(own), .. }) = app.storage() else { panic!() };
    assert_eq!((own.path.as_str(), own.password.as_str()), (r"\\nas\clips", "password"));

    app.storage_does(StorageState { doing: Doing::Uploading, ..StorageState::default() });
    let mut page = app.page("nas");
    assert!(page.sees("Uploading"));
    page.click("Pause");
    assert!(app.did().contains(&Op::Storage(StorageOp::Pause(true))));
}

/// An add-on whose service signs the addresses.
#[derive(Default)]
struct Cloud;

impl Addon for Cloud {
    fn setup(app: &mut Setup<Self>) {
        app.provide::<Signs>();
    }
}

impl ProvideSigns for Cloud {
    async fn begin(&self, file: Begin) -> Result<Begun> {
        Ok(Begun { upload: file.name, parts: 1 })
    }
    async fn held(&self, _: String) -> Result<Vec<HeldPart>> {
        Ok(Vec::new())
    }
    async fn parts(&self, _: WhichParts) -> Result<Vec<PartAddress>> {
        Err(Error::of(FaultKind::Full, "The storage is full"))
    }
    async fn finish(&self, _: String) -> Result<Stored> {
        Ok(Stored::default())
    }
    async fn give_up(&self, _: String) -> Result {
        Ok(())
    }
    async fn ended(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn look(&self, _: String) -> Result<Stored> {
        Ok(Stored::default())
    }
    async fn read(&self, _: String) -> Result<ReadAddress> {
        Ok(ReadAddress::default())
    }
    async fn reads(&self, _: Vec<String>) -> Result<Vec<ObjectAddress>> {
        Ok(Vec::new())
    }
    async fn list(&self) -> Result<Vec<Stored>> {
        Ok(Vec::new())
    }
    async fn delete(&self, _: String) -> Result {
        Ok(())
    }
    async fn unshare(&self, _: ClipId, _: String) -> Result {
        Ok(())
    }
}

#[test]
fn the_app_asks_an_add_on_for_addresses_and_hears_why_there_are_none() {
    let mut app = TestApp::<Cloud>::new();
    let file = Begin { name: "Ace.mp4".into(), ..Begin::default() };
    assert_eq!(app.other(Signs.begin(file)).unwrap().upload, "Ace.mp4");
    let full = app.other(Signs.parts(WhichParts::default())).unwrap_err();
    assert_eq!(full.kind(), Some(FaultKind::Full));
}

#[test]
fn a_clip_is_sent_only_with_the_permission_for_it() {
    let mut app = TestApp::<Cloud>::new();
    let clip = app.clip(clip("cs2"));
    app.addon(|_| storage::send([clip]));
    assert_eq!(app.failed().len(), 1);
}

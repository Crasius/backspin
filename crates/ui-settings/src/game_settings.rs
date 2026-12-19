//! What each HUD game is set to, of what its screen rules need (`bsp_games::hud_needs`): its
//! language and its colour mode, read from the files its crate names, for the badges under the
//! game's banner (`logic::integrations::badges::needs`).
//!
//! - **Who reads.** The app does, not the recorder: only this page uses it, the app links no
//!   engine crate (RL005/RL006) and the recorder never waits on the app. The read needs nothing
//!   from the recorder either, so the badges read the same whether the recorder runs or not.
//! - **The roots.** `AppData\Local` is the parent of the app's local folder, which comes from the
//!   shell's known folder (`bsp_store::paths`); the Steam folder is the one the games' pictures
//!   use (`Setup::steam`). A test gives both as its own temp folders.
//! - **One read per file.** A job reads each file once, and both settings that live in one file
//!   come from that one text.
//! - **The badges** are made once per read (UR-02), not per frame ([`GameSettings::badges`]).
//! - **On a worker** (RS-DONT-06): a read waits on the disk. It starts when a HUD game's Auto clips
//!   tab shows, and again after [`REREAD`] seconds while it stays, so a setting the user changed
//!   shows on the next frames of input. Until the first read is in, the badges read as for settings
//!   not known ([`Found::default`]).
//! - **No touch of the game** (rule `anticheat`): a plain settings file of the game or the Steam
//!   client, opened for reading with Rust's default sharing (others may read, write and delete it
//!   meanwhile), at most [`MAX_BYTES`] of it, never written; no process handle.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_integration::{ColourMode, HudDef, HudNeeds, Setting, SettingFile};
use bsp_model::game::{GameId, GameProfile};
use egui::Context;
use ui_base::runtime::Spawner;

use crate::logic::integrations::badges::{self, Badge};

/// How old a read may get while the tab shows, in seconds (our own number: a change in Steam
/// needs the game restarted anyway).
pub(crate) const REREAD: f64 = 30.0;
/// The most of a settings file read (our own bound: the files seen are 2 KB and 62 KB).
const MAX_BYTES: u64 = 1024 * 1024;

/// What a read found of a game's settings; `None` for a setting not known (no file, nothing in
/// it, or the game keeps it nowhere known).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The game's language tag (`en`, `de-DE`).
    pub language: Option<String>,
    pub colours: Option<ColourMode>,
}

/// Where the files lie below (module doc, The roots).
#[derive(Clone, Debug)]
struct Roots {
    local_app_data: Option<PathBuf>,
    steam: Option<PathBuf>,
}

/// One game's settings as last read.
struct Entry {
    /// `None` until the first read is in.
    found: Option<Found>,
    /// When (egui's time) the read under way or the last one started.
    asked: f64,
    /// The badges for `found`, made when first drawn.
    badges: Option<Vec<Badge>>,
}

/// The reads of the games' settings (module doc).
pub(crate) struct GameSettings {
    roots: Roots,
    spawner: Spawner,
    read: HashMap<GameId, Entry>,
    pending: usize,
    send: Sender<(GameId, Found)>,
    done: Receiver<(GameId, Found)>,
}

impl GameSettings {
    /// The reads below the parent of the app's local folder `local` and the Steam folder
    /// `steam` (module doc, The roots).
    pub(crate) fn new(local: &Path, steam: Option<PathBuf>, spawner: Spawner) -> Self {
        let roots = Roots { local_app_data: local.parent().map(Path::to_path_buf), steam };
        let (send, done) = mpsc::channel();
        Self { roots, spawner, read: HashMap::new(), pending: 0, send, done }
    }

    /// The needs badges of the HUD game `game`, whose profiles are `hud` and whose needs are
    /// `needs`, for its settings as last read (`logic::integrations::badges::needs`); starts a
    /// read when there is none or the last one is [`REREAD`] old.
    pub(crate) fn badges(
        &mut self,
        ctx: &Context,
        game: &GameProfile,
        (hud, needs): (&HudDef, HudNeeds),
        now: f64,
    ) -> &[Badge] {
        self.take();
        let id = &game.id;
        let due = self.read.get(id).is_none_or(|entry| now - entry.asked >= REREAD);
        // A game that keeps neither setting anywhere known is never read.
        let reads = needs.language.is_some() || needs.colours.setting().is_some();
        if due && reads {
            self.start(ctx, id, needs);
        }
        let entry =
            self.read.entry(id.clone()).or_insert(Entry { found: None, asked: now, badges: None });
        if due {
            entry.asked = now;
        }
        let found = entry.found.clone().unwrap_or_default();
        entry.badges.get_or_insert_with(|| badges::needs(&game.name, hud, &needs, &found))
    }

    /// Whether a read is under way.
    pub(crate) const fn is_reading(&self) -> bool {
        self.pending > 0
    }

    fn start(&mut self, ctx: &Context, game: &GameId, needs: HudNeeds) {
        let (send, ctx, game) = (self.send.clone(), ctx.clone(), game.clone());
        let roots = self.roots.clone();
        let app = bsp_games::steam_app_id(&game);
        self.pending += 1;
        self.spawner.spawn(move || {
            let mut texts = Texts { roots: &roots, app, read: HashMap::new() };
            let found = Found {
                language: needs.language.and_then(|setting| texts.value(setting)),
                colours: needs.colours.setting().and_then(|setting| texts.value(setting)),
            };
            // The page went away when nobody receives; nothing waits for the read then.
            let _gone = send.send((game, found));
            ctx.request_repaint();
        });
    }

    /// Keeps every read that ended.
    fn take(&mut self) {
        while let Ok((game, found)) = self.done.try_recv() {
            self.pending = self.pending.saturating_sub(1);
            if let Some(entry) = self.read.get_mut(&game)
                && entry.found.as_ref() != Some(&found)
            {
                entry.found = Some(found);
                entry.badges = None;
            }
        }
    }
}

/// The files one job read (module doc, One read per file).
struct Texts<'a> {
    roots: &'a Roots,
    app: Option<u32>,
    read: HashMap<SettingFile, Option<String>>,
}

impl Texts<'_> {
    /// The value of `setting` from its file's text, the file read once per job.
    fn value<T>(&mut self, setting: Setting<T>) -> Option<T> {
        let (roots, app) = (self.roots, self.app);
        let text = self
            .read
            .entry(setting.file)
            .or_insert_with(|| file_of(setting.file, roots, app).and_then(|file| text_of(&file)));
        text.as_deref().and_then(setting.read)
    }
}

/// The file `file` names under `roots`; `app` is the game's Steam app. `None` when its root or,
/// for a Steam manifest, no library holds it.
fn file_of(file: SettingFile, roots: &Roots, app: Option<u32>) -> Option<PathBuf> {
    match file {
        SettingFile::LocalAppData(parts) => {
            let mut path = roots.local_app_data.clone()?;
            path.extend(parts);
            Some(path)
        }
        SettingFile::SteamManifest => steam_manifest(roots.steam.as_deref()?, app?),
    }
}

/// The app manifest of `app` in the first Steam library that holds it: the Steam folder's own,
/// then those `libraryfolders.vdf` lists.
fn steam_manifest(steam: &Path, app: u32) -> Option<PathBuf> {
    let listed = text_of(&steam.join("steamapps").join("libraryfolders.vdf"))
        .map(|text| bsp_integration::language::steam_library_paths(&text))
        .unwrap_or_default();
    let libraries =
        std::iter::once(steam.to_path_buf()).chain(listed.into_iter().map(PathBuf::from));
    let name = format!("appmanifest_{app}.acf");
    libraries.map(|library| library.join("steamapps").join(&name)).find(|file| file.is_file())
}

/// The text of `file`, at most [`MAX_BYTES`] of it (module doc, No touch of the game); `None`
/// when it cannot be read or is no UTF-8.
fn text_of(file: &Path) -> Option<String> {
    let mut text = String::new();
    File::open(file).ok()?.take(MAX_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Steam manifest is found in the library `libraryfolders.vdf` lists, not only in the
    /// Steam folder.
    #[test]
    fn a_steam_manifest_is_found_in_a_listed_library() {
        let root = std::env::temp_dir().join(format!("ui-settings-steam-{}", std::process::id()));
        let _absent = std::fs::remove_dir_all(&root);
        let (steam, library) = (root.join("Steam"), root.join("Library"));
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        std::fs::create_dir_all(library.join("steamapps")).unwrap();
        let listed = library.display().to_string().replace('\\', "\\\\");
        let folders = format!("\"libraryfolders\" {{ \"1\" {{ \"path\" \"{listed}\" }} }}");
        std::fs::write(steam.join("steamapps").join("libraryfolders.vdf"), folders).unwrap();
        assert_eq!(steam_manifest(&steam, 7), None, "no library holds it");
        let manifest = library.join("steamapps").join("appmanifest_7.acf");
        std::fs::write(&manifest, "\"AppState\" {}").unwrap();
        assert_eq!(steam_manifest(&steam, 7), Some(manifest));
        let _kept = std::fs::remove_dir_all(&root);
    }
}

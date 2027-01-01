# Languages

Backspin speaks English, German and Spanish. Each crate that shows words keeps them in its own folder, one JSON file per language: `crates/<crate>/locales/en.json`, `de.json` and `es.json`. An add-on and a game do the same, so they bring their languages with them ([addons/languages.md](addons/languages.md)). The language changes at once, without a restart. The code behind it is `crates/bsp-i18n`; `crates/backspin-words` reads the messages for the app and for add-ons.

## The files
Keys are nested by the place that shows the words. English is the source; every other file has the same keys.

```json
{
  "delete": {
    "title": "Delete this clip?",
    "done": "{count, plural, one {# clip} other {# clips}} deleted from {folder}"
  }
}
```

```json
{
  "delete": {
    "title": "Diesen Clip löschen?",
    "done": "Aus {folder} gelöscht: {count, plural, one {# Clip} other {# Clips}}"
  }
}
```

A message is written in the ICU message format, which Angular, React (FormatJS) and most translation tools use:

| You write | You get |
|---|---|
| `{folder}` | the value; put it wherever your language needs it |
| `{count, number}` | a number with its thousands parted, "1,234" or "1.234" |
| `{count, plural, =0 {no clips} one {# clip} other {# clips}}` | the form for the amount; `#` is the amount |
| `{place, selectordinal, one {#st} two {#nd} few {#rd} other {#th}}` | the form for a rank |
| `{state, select, on {is on} other {is off}}` | the form for a word |
| `'{'` | a brace as itself |

- A language needs the plural forms Unicode gives it: `one` and `other` in English and German, `one`, `many` and `other` in Spanish, `one`, `few`, `many` and `other` in Polish. The check names a missing one.
- Write whole sentences. A sentence put together from parts cannot be translated.
- Every value of the English message appears in the translation, in any order.

## In the code
```rust
bsp_i18n::catalog!("en", "de", "es");          // once, in the crate root

ui.label(t!("delete.title"));            // &'static str, no allocation
t!("delete.done", count, folder = name)  // String
const TITLE: Text = text!("delete.title"); // for a table; TITLE.get() says it
kept!("delete.done", count, folder = name) // Kept: said() later, source() for the log
```

- Say words where they are drawn. A state that is kept holds a `Text`, a `Kept`, an enum or the values, never finished words; a cache of words carries the language it was built in and is built again after a switch.
- Never compare words or branch on them, and never build a key at run time: `match` over `t!`.
- Numbers, sizes and dates go through `bsp_i18n::{integer, decimal}` or a message.
- What a file keeps (a sidecar, the settings, a log) stays in English or is an id. `bsp_i18n::in_english` says a built title so. Only a reason that comes from elsewhere is written as it was said: why a move waits in the app's state file, why a command failed in a log.

Each `catalog!` adds a test to its crate. It fails when a message does not read, a key or a value is missing in a language, the code asks for a key no file has, or a key is not used any more: `cargo test -p <crate> locales`.

## An add-on's manifest
The app shows an add-on's name before its program runs, so `addon.json` holds those few words in other languages itself:

```json
"translations": {
  "de": { "name": "Netzwerkfreigabe (NAS)", "titles": { "settings": "Netzwerk (NAS)" } }
}
```

## A new language
1. Add its row to `LANGUAGES` in `crates/bsp-i18n/src/language.rs`, with your name and page as its `translator`, and its `translation` row in `crates/ui-settings/src/ui/table.rs`: Settings, About then credits you.
2. Add its plural forms and number signs to `crates/backspin-words/src/rules.rs`: add-ons take them from there, because Unicode's tables are too large for each of them.
3. Copy each `en.json` to `<tag>.json` and translate it.
4. Add the tag to each crate's `catalog!` line and to each `addon.json`.

The embedded font, Inter, covers Latin, Greek and Cyrillic scripts.

## German words
| English | German |
|---|---|
| clip, library, replay buffer | Clip, Bibliothek, Replay-Puffer |
| recorder, recording | Recorder, Aufnahme |
| settings, add-on, storage | Einstellungen, Add-on, Speicher |
| kill, headshot, assist, death | Kill, Kopfschuss, Assist, Tod |
| multi-kill, ace, clutch, knock | Multikill, Ace, Clutch, Knock |
| bitrate, frame rate, hotkey | Bitrate, Bildrate, Tastenkürzel |
| preset | Vorlage |
| trim, export, upload | zuschneiden, exportieren, hochladen |
| download, get, fetch, bring back | runterladen |
| tray | Infobereich |

The app says "du". Buttons are infinitives: "Speichern", "Erneut versuchen". Say what a German would say at that place, not what the English words say: a clip is "runtergeladen", never "geholt". Sentences stay as short as the English ones, because the same room holds them.

## Spanish words
Neutral Latin American Spanish that reads as players talk: what they say in English stays English.

| English | Spanish |
|---|---|
| clip, library, replay buffer | clip, biblioteca, replay buffer |
| recorder, recording | grabador, grabación |
| settings, add-on, storage | ajustes, add-on, almacenamiento |
| kill, headshot, assist, death | kill, headshot, asistencia, muerte |
| multi-kill, ace, clutch, knock | multikill, ace, clutch, knock |
| bitrate, frame rate, hotkey | bitrate, FPS, atajo |
| preset, overlay, encoder, driver | preset, overlay, encoder, driver |
| trim, export, upload | recortar, exportar, subir |
| tray | bandeja del sistema |

The app says "tú". Buttons are infinitives: "Guardar", "Reintentar". Translated by [Nolardz](https://github.com/Nolardz).

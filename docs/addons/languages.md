# Languages

Backspin speaks English, German and Spanish, and an add-on brings its own words in the same way. They are files beside your `Cargo.toml`, one per language, all with the same keys. `locales/en.json`:

```json
{
  "addon": { "name": "Clip goal", "description": "How many clips you want this week, and how far you are." },
  "week": "{clips} of {goal} clips this week",
  "more": "One more"
}
```

`locales/de.json`:

```json
{
  "addon": { "name": "Clip-Ziel", "description": "Wie viele Clips du diese Woche willst und wie weit du bist." },
  "week": "{clips} von {goal} Clips diese Woche",
  "more": "Einer mehr"
}
```

`cargo backspin new` puts the files there. In the code you say a key:

| You write | You get |
|---|---|
| `t!("more")` | the words, as a `&'static str` |
| `t!("week", clips = week.len(), goal)` | the words with their values, as a `String` |
| `text!("more")` | a `Text` for a table or a constant; `.get()` says it |

- A key or a value that `en.json` does not have is a compile error at its line, with the one you may have meant.
- A user who switches the language sees it at once, on every open view.
- What a translation lacks is said in English. `cargo backspin test` names the file and the key, and fails until it is there. A key that no code says fails too, so nobody translates it for nothing. An add-on in one language is a whole add-on: a file that is not there lacks nothing.
- To be sure of yours, name the languages in the `Cargo.toml` of the workspace: with `languages = ["de", "es"]` under `[workspace.metadata.backspin]`, `cargo backspin pack` refuses an add-on that lacks a word in one of them. Backspin's own are packed that way.

## A message

It is the ICU format most translation tools know: `{place}` for a value, `{count, plural, one {# clip} other {# clips}}` for an amount, and a few more. Spanish has a third form for amounts, for a million and its like: `{count, plural, one {# clip} many {# de clips} other {# clips}}`. The rest: [localization.md](../localization.md#the-files) has the table. Write whole sentences; one put together from parts cannot be translated.

Numbers in a message follow the language with `{size, number}`. Days and times come from `time`, which writes them as the user does. How long something lasts, or where it is in a clip, is `text(time_text(clip.length))`; with `.decimals(2)` it is `0:14.25` in English and `0:14,25` in German.

## Titles, names and settings

Titles and reasons in `setup` are words like any other: `app.page("week", t!("addon.name"), Self::page)`. The name and the description of the add-on are `addon.name` and `addon.description`.

Settings stand under the name of their field, groups and choices under theirs:

```json
{
  "settings": {
    "with_title": "Write the clip's title into the message",
    "longest": { "name": "Longest video", "hint": "Longer ones are cut at the end.", "unit": "s" }
  },
  "groups": { "video": "Video" },
  "choices": { "order": { "best": "The best last", "time": "As they happened" } }
}
```

`group = "video"` in the struct is then the key, and `Order::Best` finds `choices.order.best`. A field without words does not compile. The words of a field stand there alone: a `unit` or a `placeholder` in the file goes without the one in `#[setting(..)]`.

A theme has no code, so its `addon.json` holds them itself:

```json
"translations": {
  "de": { "name": "Blaupause", "description": "Tiefes Blau, gezeichnet mit spitzem gelbem Stift." }
}
```

## What has no language

Say words where you draw them. What stays with a clip, goes into a file or to somebody else has none: keep an id, a number or an enum, and turn it into words in the view. A key is never put together while it runs; `match` over `t!` instead.

## In a test

`TestApp` speaks English, and `app.speaks("de")` is the user who switches.

## What it costs

English is in the module, each message where it is said. The other languages are files of the package, and only the one in use is loaded.

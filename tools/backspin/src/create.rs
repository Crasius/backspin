//! `backspin new`: a small add-on that already does something, with its test.

use std::fs;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use backspin_contract::package::is_id;

use crate::{Result, say};

/// What an add-on can start as.
struct Kind {
    name: &'static str,
    what: &'static str,
    /// The files of a working one called `MyAddon`; the author's name takes its place.
    files: &'static [(&'static str, &'static str)],
}

const THEME: &str = "theme";

macro_rules! template {
    ($kind:literal) => {
        &[
            ("src/lib.rs", include_str!(concat!("../templates/", $kind, "/lib.rs"))),
            ("locales/en.json", include_str!(concat!("../templates/", $kind, "/en.json"))),
            ("locales/de.json", include_str!(concat!("../templates/", $kind, "/de.json"))),
            ("locales/es.json", include_str!(concat!("../templates/", $kind, "/es.json"))),
        ]
    };
}

const KINDS: &[Kind] = &[
    Kind { name: "page", what: "a page of its own", files: template!("page") },
    Kind { name: "wall", what: "clips of a game in groups on the wall", files: template!("wall") },
    Kind {
        name: "clip",
        what: "an entry in a clip's menu, and a badge on its card",
        files: template!("clip"),
    },
    Kind { name: "command", what: "something to do by a key", files: template!("command") },
    Kind {
        name: THEME,
        what: "colors, without any code",
        files: &[("addon.json", include_str!("../templates/theme.json"))],
    },
];

/// The manifest in a workspace that knows the SDK and takes the folder in, as `addons/` here does,
/// and in no other.
const IN_WORKSPACE: &str = include_str!("../templates/Cargo.workspace.toml");
const ALONE: &str = include_str!("../templates/Cargo.alone.toml");
/// Where somebody outside this repository gets the SDK: the one this tool was released with.
const SDK: &str = r#"{ git = "https://github.com/Crasius/backspin" }"#;
const RELEASED: &str = concat!(
    r#"{ git = "https://github.com/Crasius/backspin", tag = "v"#,
    env!("CARGO_PKG_VERSION"),
    r#"" }"#
);

pub(crate) fn create(words: &[String]) -> Result {
    let mut words = words.to_vec();
    let called = match words.iter().position(|own| own == "--title") {
        Some(at) if at + 1 < words.len() => words.drain(at..at + 2).next_back(),
        Some(_) => {
            return Err("`--title` needs the title behind it: `--title \"Coach\"`".to_owned());
        }
        None => None,
    };
    let (name, kind) = match words.as_slice() {
        [name] => (name, ask()?),
        // `--theme` is as good as `theme`.
        [name, kind] => (name, named(kind.trim_start_matches("--"))?),
        _ => return Err("`backspin new <name>`: small letters, with `-` between words".to_owned()),
    };
    if !is_id(name) {
        return Err(format!(
            "`{name}` is no name: small letters and digits, with `-` between words"
        ));
    }
    let here = std::env::current_dir().map_err(|error| error.to_string())?;
    let folder = here.join(name);
    if folder.exists() {
        return Err(format!("{} is there already", folder.display()));
    }
    let title = called.unwrap_or_else(|| title(name));
    for (file, content) in files((name, &title), kind, &here) {
        write(&folder.join(file), &content)?;
    }
    // `addons/backspin.cmd` works from the folder above; the installed tool from any.
    let called = std::env::var("BACKSPIN_CALLED").ok();
    say(next_steps(name, kind.name != THEME, called.as_deref()));
    Ok(())
}

fn next_steps(name: &str, has_code: bool, called: Option<&str>) -> String {
    let (first, tool, behind) = match called {
        Some(own) => (String::new(), own, format!(" {name}")),
        None => (format!("  cd {name}\n"), "cargo backspin", String::new()),
    };
    let test = format!("  {tool} test{behind}   its test, without Backspin\n");
    let test = if has_code { test } else { String::new() };
    format!(
        "{name} is there. Next:\n\n{first}{test}  \
         {tool} dev{behind}    it is in your Backspin, and changes on every save"
    )
}

fn named(word: &str) -> Result<&'static Kind> {
    let names: Vec<_> = KINDS.iter().map(|kind| kind.name).collect();
    let kind = KINDS.iter().find(|kind| kind.name == word);
    kind.ok_or_else(|| format!("`{word}` is none of {}", names.join(", ")))
}

fn ask() -> Result<&'static Kind> {
    if !std::io::stdin().is_terminal() {
        return named("page");
    }
    say("What does it start with?\n");
    for (at, kind) in KINDS.iter().enumerate() {
        say(format!("  {}  {:<8} {}", at + 1, kind.name, kind.what));
    }
    say(format!("\n1 to {}, or Enter for the first:", KINDS.len()));
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer).map_err(|error| error.to_string())?;
    let answer = answer.trim();
    let number = if answer.is_empty() { Ok(1) } else { answer.parse::<usize>() };
    match number {
        Ok(number) => {
            KINDS.get(number.wrapping_sub(1)).ok_or_else(|| format!("there is no {number}"))
        }
        Err(_) => named(answer),
    }
}

fn files((id, title): (&str, &str), kind: &Kind, here: &Path) -> Vec<(&'static str, String)> {
    // The struct is called as the add-on is, where code can say that.
    let code: String = title.to_lowercase().replace(' ', "-");
    let code = if is_id(&code) { code } else { id.to_owned() };
    let own = |text: &str| {
        let text = text.replace("\r\n", "\n").replace("MyAddon", &type_name(&code));
        text.replace("My addon", &title.replace(['"', '\\'], "")).replace("my-addon", id)
    };
    let manifest = (kind.name != THEME).then(|| ("Cargo.toml", own(&manifest(here, id))));
    let files = kind.files.iter().map(|(file, text)| (*file, own(text)));
    manifest.into_iter().chain(files).collect()
}

fn manifest(here: &Path, id: &str) -> String {
    let manifests = here.ancestors().filter_map(|folder| {
        let own = fs::read_to_string(folder.join("Cargo.toml")).ok()?;
        own.contains("[workspace").then_some((folder, own))
    });
    // The nearest one is the one cargo takes.
    if let Some((folder, own)) = manifests.into_iter().next()
        && own.contains("[workspace.dependencies]")
        && own.lines().any(|line| line.starts_with("backspin ="))
        && here.strip_prefix(folder).is_ok_and(|path| takes_in(&own, &path.join(id)))
    {
        return IN_WORKSPACE.to_owned();
    }
    let Some(sdk) = sdk_around(here) else { return ALONE.replace(SDK, RELEASED) };
    let path = sdk.display().to_string().replace('\\', "/");
    ALONE.replace(SDK, &format!("{{ path = \"{path}\" }}"))
}

/// Whether `workspace` has the folder at `path` in it among its `members`, by a name or by `*`.
fn takes_in(workspace: &str, path: &Path) -> bool {
    let members = workspace.split("\nmembers = [").nth(1).and_then(|own| own.split(']').next());
    let mut patterns = members.unwrap_or_default().split('"').skip(1).step_by(2);
    patterns.any(|own| {
        // `*/src/..` is `*` where only a folder with code counts.
        let own = own.strip_suffix("/src/..").unwrap_or(own);
        let mut names = path.iter();
        let is_like = own
            .split('/')
            .all(|own| names.next().is_some_and(|name| own == "*" || name.to_str() == Some(own)));
        is_like && names.next().is_none()
    })
}

/// The SDK of the repository we stand in.
fn sdk_around(here: &Path) -> Option<PathBuf> {
    let mut sdks = here.ancestors().map(|folder| folder.join("crates/backspin"));
    sdks.find(|sdk| sdk.join("Cargo.toml").is_file())
}

/// `clip-of-the-day` as `ClipOfTheDay`.
fn type_name(id: &str) -> String {
    let name: String = id.split('-').map(capital).collect();
    // A type never begins with a digit.
    if name.starts_with(|c: char| c.is_ascii_digit()) { format!("A{name}") } else { name }
}

/// `clip-of-the-day` as `Clip of the day`.
fn title(id: &str) -> String {
    capital(&id.replace('-', " "))
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

fn write(file: &Path, content: &str) -> Result {
    let folder = file.parent().unwrap_or(file);
    let written = fs::create_dir_all(folder).and_then(|()| {
        fs::File::create_new(file).and_then(|mut file| file.write_all(content.as_bytes()))
    });
    written.map_err(|error| format!("{}: {error}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_one_carries_its_name_everywhere() {
        for kind in KINDS {
            let id = "clip-of-the-day";
            let files = files((id, &title(id)), kind, Path::new("Z:/nowhere"));
            for (file, content) in files {
                let mut own = ["MyAddon", "My addon", "my-addon"].iter();
                assert_eq!(own.find(|own| content.contains(**own)), None, "{}: {file}", kind.name);
                let is_named = content.contains("Clip of the day") || file == "Cargo.toml";
                assert!(is_named, "{}: {file}", kind.name);
            }
        }
        assert_eq!(type_name("clip-of-the-day"), "ClipOfTheDay");
        assert_eq!(type_name("2d-clips"), "A2dClips");
    }

    #[test]
    fn what_it_says_to_do_next_works_where_the_author_stands() {
        let here = next_steps("clip-goal", true, Some(r".\backspin.cmd"));
        assert!(here.contains("\n  .\\backspin.cmd test clip-goal "), "{here}");
        assert!(!here.contains("cd "), "{here}");
        let installed = next_steps("clip-goal", true, None);
        assert!(installed.contains("\n  cd clip-goal\n  cargo backspin test "), "{installed}");
        assert!(!next_steps("my-colors", false, None).contains("test"));
    }

    /// Regression: it followed the newest state of the repository, which the installed Backspin may not run.
    #[test]
    fn one_outside_the_repository_gets_the_sdk_this_tool_was_released_with() {
        let own = manifest(Path::new("Z:/nowhere"), "my-page");
        let version = env!("CARGO_PKG_VERSION");
        assert!(own.contains(&format!("backspin\", tag = \"v{version}\" }}")), "{own}");
    }

    #[test]
    fn a_title_is_what_the_user_reads_and_the_code_calls_it() {
        let named = |title: &str| {
            let files = files(("c", title), &KINDS[0], Path::new("Z:/nowhere"));
            let of = |own: &str| files.iter().find(|(file, _)| *file == own).unwrap().1.clone();
            (of("src/lib.rs"), of("locales/en.json"), of("Cargo.toml"))
        };
        let (code, words, manifest) = named("Match coach");
        assert!(code.contains("struct MatchCoach") && words.contains("Match coach"), "{words}");
        assert!(manifest.contains("name = \"c\""), "{manifest}");
        assert!(named("Übung").0.contains("struct C"), "a name code cannot have");
    }

    #[test]
    fn one_belongs_to_the_workspace_that_takes_its_folder_in() {
        let own = "[workspace]\nmembers = [\n  \"*/src/..\",\n  \"examples/*\", \"one/two\",\n]\n";
        let takes = |path: &str| takes_in(own, Path::new(path));
        assert!(takes("my-page") && takes("examples/my-page") && takes("one/two"));
        assert!(!takes("one/three") && !takes("target/tmp/my-page"));
        assert!(!takes_in("[workspace]\n", Path::new("my-page")));
    }
}

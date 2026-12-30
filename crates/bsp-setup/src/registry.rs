//! The setup's registry entries, all under HKCU: the Apps & Features entry
//! `...\Uninstall\Backspin` and, on uninstall only, the recorder's autostart value. The
//! entry's values are built here as plain data ([`entry`]) and written through [`Registry`], whose
//! real form is `platform::registry::User` and whose test form keeps them in memory.
//!
//! The install folder is found again from the entry's `InstallLocation`; the installed add-ons
//! from the folder itself (`addons2\<id>\addon.json`), so the registry holds no list of them.

use std::io;
use std::path::{Path, PathBuf};

use crate::layout::{PUBLISHER, Places, RUN_VALUE, SETUP_EXE};

/// A value of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Number(u32),
}

/// The keys under HKCU the setup reads and writes. Every path is relative to HKCU.
pub trait Registry {
    /// The value `name` of `key`; `None` when the key or the value does not exist.
    fn text(&self, key: &str, name: &str) -> io::Result<Option<String>>;
    /// Creates `key` when needed and sets `name`.
    fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()>;
    /// Deletes the value; a missing one is no error.
    fn delete_value(&self, key: &str, name: &str) -> io::Result<()>;
    /// Deletes the key and everything under it; a missing one is no error.
    fn delete_key(&self, key: &str) -> io::Result<()>;
}

/// The Uninstall entry's values for an install in `dir` of `version` taking `bytes`.
pub fn entry(dir: &Path, version: &str, bytes: u64) -> Vec<(&'static str, Value)> {
    let setup = dir.join(SETUP_EXE);
    let setup = setup.display();
    let kib = u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX);
    vec![
        ("DisplayName", Value::Text("Backspin".to_owned())),
        ("DisplayVersion", Value::Text(version.to_owned())),
        ("Publisher", Value::Text(PUBLISHER.to_owned())),
        ("DisplayIcon", Value::Text(format!("{},0", dir.join(bsp_model::exe::APP).display()))),
        ("InstallLocation", Value::Text(dir.display().to_string())),
        ("UninstallString", Value::Text(format!("\"{setup}\" --uninstall"))),
        ("QuietUninstallString", Value::Text(format!("\"{setup}\" --uninstall --quiet"))),
        // Modify opens the setup's maintenance view: the add-ons are changed there.
        ("ModifyPath", Value::Text(format!("\"{setup}\""))),
        ("NoRepair", Value::Number(1)),
        ("EstimatedSize", Value::Number(kib)),
    ]
}

/// Writes the Uninstall entry.
pub fn write_entry(
    registry: &dyn Registry,
    places: &Places,
    values: &[(&'static str, Value)],
) -> io::Result<()> {
    let key = places.uninstall_key();
    values.iter().try_for_each(|(name, value)| registry.set(&key, name, value))
}

/// The install folder the Uninstall entry names, if there is an entry.
pub fn installed_dir(registry: &dyn Registry, places: &Places) -> io::Result<Option<PathBuf>> {
    let location = registry.text(&places.uninstall_key(), "InstallLocation")?;
    Ok(location.filter(|text| !text.trim().is_empty()).map(PathBuf::from))
}

/// The version the Uninstall entry names.
pub fn installed_version(registry: &dyn Registry, places: &Places) -> io::Result<Option<String>> {
    registry.text(&places.uninstall_key(), "DisplayVersion")
}

/// Removes the Uninstall entry, and the recorder's autostart value when it starts the recorder of
/// `dir` (a value of another copy, a `dist\` the user runs, stays).
pub fn remove(registry: &dyn Registry, places: &Places, dir: &Path) -> io::Result<()> {
    let run_key = places.run_key();
    if let Some(command) = registry.text(&run_key, RUN_VALUE)?
        && starts_from(&command, dir)
    {
        registry.delete_value(&run_key, RUN_VALUE)?;
    }
    registry.delete_key(&places.uninstall_key())
}

/// Whether the command line `command` starts a program inside `dir`.
fn starts_from(command: &str, dir: &Path) -> bool {
    let program = command.trim_start().trim_start_matches('"');
    let program = program.split('"').next().unwrap_or_default();
    let folder = Path::new(program).parent().map(|parent| parent.to_string_lossy().to_lowercase());
    folder
        .is_some_and(|folder| folder == dir.to_string_lossy().trim_end_matches('\\').to_lowercase())
}

/// The registry in memory: the unit tests' [`Registry`].
#[cfg(test)]
#[derive(Default)]
pub struct Memory {
    pub values: std::sync::Mutex<std::collections::BTreeMap<(String, String), Value>>,
}

#[cfg(test)]
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

#[cfg(test)]
impl Registry for Memory {
    fn text(&self, key: &str, name: &str) -> io::Result<Option<String>> {
        let values = lock(&self.values);
        Ok(match values.get(&(key.to_owned(), name.to_owned())) {
            Some(Value::Text(text)) => Some(text.clone()),
            _ => None,
        })
    }

    fn set(&self, key: &str, name: &str, value: &Value) -> io::Result<()> {
        lock(&self.values).insert((key.to_owned(), name.to_owned()), value.clone());
        Ok(())
    }

    fn delete_value(&self, key: &str, name: &str) -> io::Result<()> {
        lock(&self.values).remove(&(key.to_owned(), name.to_owned()));
        Ok(())
    }

    fn delete_key(&self, key: &str) -> io::Result<()> {
        lock(&self.values).retain(|(stored, _), _| stored != key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        Places { registry_root: r"Software\Test".to_owned(), start_menu: None, user: None }
    }

    #[test]
    fn the_entrys_size_is_rounded_up_to_whole_kib() {
        let values = entry(Path::new(r"C:\Programs\Backspin"), "0.2.0", 2049);
        let size = values.iter().find(|(name, _)| *name == "EstimatedSize").map(|(_, value)| value);
        assert_eq!(size, Some(&Value::Number(3)));
    }

    #[test]
    fn removal_leaves_the_autostart_of_another_copy() {
        let dir = Path::new(r"C:\Programs\Backspin");
        let registry = Memory::default();
        let run = places().run_key();
        let other = r#""D:\dev\dist\Backspin Recorder.exe" --autostart"#;
        registry.set(&run, RUN_VALUE, &Value::Text(other.into())).unwrap();
        remove(&registry, &places(), dir).unwrap();
        assert_eq!(registry.text(&run, RUN_VALUE).unwrap().as_deref(), Some(other));
    }
}

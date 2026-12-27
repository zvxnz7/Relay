//! Persist and register the two monitor-switching shortcuts.
use crate::{AppError, Result, commands::session::Session};
use relay_identity::{DataRole, default_data_dir};
use relay_input::{KeyCode, SwitchShortcut};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::PathBuf, sync::Mutex};
use tauri::{Manager, State};
use tauri_plugin_global_shortcut::GlobalShortcutExt;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Bindings {
    next: String,
    previous: String,
}

impl Default for Bindings {
    fn default() -> Self {
        Self {
            next: "Control+Alt+F9".into(),
            previous: "Control+Alt+F10".into(),
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutStatus {
    bindings: Bindings,
    supported: bool,
    registered: bool,
    error: Option<String>,
}

pub struct Shortcuts(Mutex<ShortcutStatus>);

fn error(message: impl ToString) -> AppError {
    AppError::Controller(message.to_string())
}

fn disabled_by_environment() -> bool {
    std::env::var_os("RELAY_DISABLE_GLOBAL_SHORTCUTS").is_some()
}

fn path() -> PathBuf {
    default_data_dir(DataRole::Controller).join("shortcuts.json")
}

fn parse(value: &str) -> Result<SwitchShortcut> {
    let parts: Vec<_> = value.split('+').collect();
    let (shift, key) = match parts.as_slice() {
        ["Control", "Alt", key] => (false, *key),
        ["Control", "Alt", "Shift", key] => (true, *key),
        _ => return Err(error("Use Control+Alt+[Shift+]F1 through F11")),
    };
    let key = match key {
        "F1" => KeyCode::F1,
        "F2" => KeyCode::F2,
        "F3" => KeyCode::F3,
        "F4" => KeyCode::F4,
        "F5" => KeyCode::F5,
        "F6" => KeyCode::F6,
        "F7" => KeyCode::F7,
        "F8" => KeyCode::F8,
        "F9" => KeyCode::F9,
        "F10" => KeyCode::F10,
        "F11" => KeyCode::F11,
        _ => {
            return Err(error(
                "Choose F1 through F11. F12 is reserved for emergency release.",
            ));
        }
    };
    Ok(SwitchShortcut { key, shift })
}

fn validate(bindings: &Bindings) -> Result<(SwitchShortcut, SwitchShortcut)> {
    let next = parse(&bindings.next)?;
    let previous = parse(&bindings.previous)?;
    if next == previous {
        return Err(error("Next and previous shortcuts must be different"));
    }
    Ok((next, previous))
}

fn save_at(path: &std::path::Path, bindings: &Bindings) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| error("Invalid shortcut settings path"))?;
    fs::create_dir_all(parent).map_err(error)?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(error)?;
    serde_json::to_writer_pretty(&mut file, bindings).map_err(error)?;
    file.flush().map_err(error)?;
    file.persist(path).map_err(error)?;
    Ok(())
}

fn register(app: &tauri::AppHandle, bindings: &Bindings) -> Result<()> {
    validate(bindings)?;
    if !cfg!(windows) {
        return Err(error(
            "Monitor input switching currently requires a Windows controller",
        ));
    }
    let shortcuts = app.global_shortcut();
    shortcuts.register(bindings.next.as_str()).map_err(error)?;
    if let Err(e) = shortcuts.register(bindings.previous.as_str()) {
        let rollback = shortcuts.unregister(bindings.next.as_str()).err();
        return Err(error(format!(
            "Could not register previous shortcut: {e}; rollback: {rollback:?}"
        )));
    }
    Ok(())
}

/// Load settings and report registration failures in the UI.
pub fn setup(app: &mut tauri::App) {
    let handle = app.handle().clone();
    let loaded = match fs::read(path()) {
        Ok(bytes) => serde_json::from_slice::<Bindings>(&bytes).map_err(error),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Bindings::default()),
        Err(e) => Err(error(e)),
    };
    let (bindings, load_error) = match loaded {
        Ok(bindings) => (bindings, None),
        Err(e) => (Bindings::default(), Some(e.to_string())),
    };
    let result = if disabled_by_environment() {
        Err(error("Global shortcuts are disabled by the environment"))
    } else if let Some(message) = load_error {
        Err(error(message))
    } else if !cfg!(windows) {
        Ok(())
    } else {
        register(&handle, &bindings).and_then(|()| {
            let pair = validate(&bindings)?;
            handle.state::<Session>().set_shortcuts(Some(pair))
        })
    };
    let status = ShortcutStatus {
        bindings,
        supported: cfg!(windows) && !disabled_by_environment(),
        registered: cfg!(windows) && !disabled_by_environment() && result.is_ok(),
        error: result.err().map(|e| e.to_string()),
    };
    app.manage(Shortcuts(Mutex::new(status)));
}

#[tauri::command]
pub fn shortcuts_get(state: State<'_, Shortcuts>) -> Result<ShortcutStatus> {
    Ok(state.0.lock().map_err(error)?.clone())
}

/// Replace both registrations together, restoring the old set on failure.
#[tauri::command]
pub async fn shortcuts_set(
    app: tauri::AppHandle,
    state: State<'_, Shortcuts>,
    bindings: Bindings,
) -> Result<ShortcutStatus> {
    if disabled_by_environment() {
        return Err(error("Global shortcuts are disabled by the environment"));
    }
    if !cfg!(windows) {
        return Err(error(
            "Monitor input switching requires a Windows controller",
        ));
    }
    let pair = validate(&bindings)?;
    let mut status = state.0.lock().map_err(error)?;
    let old = status.clone();
    let manager = app.global_shortcut();
    if old.registered {
        manager.unregister_all().map_err(error)?;
        status.registered = false;
        app.state::<Session>().set_shortcuts(None)?;
    }
    let result = register(&app, &bindings)
        .and_then(|()| save_at(&path(), &bindings))
        .and_then(|()| app.state::<Session>().set_shortcuts(Some(pair)));
    if let Err(e) = result {
        let cleanup = manager.unregister_all().err().map(|e| e.to_string());
        let restore = if old.registered {
            register(&app, &old.bindings).and_then(|()| {
                app.state::<Session>()
                    .set_shortcuts(Some(validate(&old.bindings)?))
            })
        } else {
            Ok(())
        };
        status.bindings = old.bindings;
        status.registered = old.registered && restore.is_ok();
        status.error = Some(format!(
            "{e}; cleanup: {cleanup:?}; restore: {:?}",
            restore.err()
        ));
        return Err(error(
            status.error.as_deref().unwrap_or("Shortcut update failed"),
        ));
    }
    *status = ShortcutStatus {
        bindings,
        supported: true,
        registered: true,
        error: None,
    };
    Ok(status.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_distinct_safe_chords() {
        assert!(validate(&Bindings::default()).is_ok());
        assert!(parse("Control+Alt+Shift+F1").unwrap().shift);
        for chord in ["Control+Alt+F12", "F9", "Control+Alt+R", "Control+Alt+F0"] {
            assert!(parse(chord).is_err());
        }
        let same = Bindings {
            next: "Control+Alt+F9".into(),
            previous: "Control+Alt+F9".into(),
        };
        assert!(validate(&same).is_err());
    }

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings/shortcuts.json");
        let bindings = Bindings::default();
        save_at(&path, &bindings).unwrap();
        let saved: Bindings = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(saved, bindings);
    }
}

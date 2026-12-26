//! Commands describing the Relay application and its host environment.

use serde::Serialize;

use crate::error::{AppError, Result};

/// Display name of the application.
pub const APP_NAME: &str = "Relay";

/// Static information about the application and the machine it runs on.
///
/// Mirrored by the `AppInfo` interface in `src/lib/tauri.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppInfo {
    /// Application name.
    pub name: String,
    /// Application version (from Cargo at compile time).
    pub version: String,
    /// Operating system family (`windows`, `linux`, `macos`, …).
    pub os: String,
    /// CPU architecture (`x86_64`, `aarch64`, …).
    pub arch: String,
    /// Hostname of the machine Relay runs on.
    pub hostname: String,
}

/// Returns the application identity and basic host information.
///
/// Used by the Overview and Settings pages, so it must never fail silently:
/// errors surface through [`AppError`] and are shown to the user.
#[tauri::command]
pub fn app_info() -> Result<AppInfo> {
    let hostname = hostname::get().map_err(|error| AppError::Hostname(error.to_string()))?;

    Ok(AppInfo {
        name: APP_NAME.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        hostname: hostname.to_string_lossy().into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_reports_application_identity() {
        let info = app_info().expect("app_info should succeed on the host");

        assert_eq!(info.name, "Relay");
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
        assert!(!info.hostname.is_empty());
        assert!(!info.os.is_empty());
        assert!(!info.arch.is_empty());
    }

    #[test]
    fn app_info_serialises_with_expected_fields() {
        let info = app_info().expect("app_info should succeed on the host");
        let json = serde_json::to_value(&info).expect("serialise AppInfo");

        for field in ["name", "version", "os", "arch", "hostname"] {
            assert!(
                json.get(field).is_some_and(|value| value.is_string()),
                "expected string field `{field}` in {json}"
            );
        }
    }
}

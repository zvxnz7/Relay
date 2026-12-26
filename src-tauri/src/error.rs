//! Application-wide error type shared by all Tauri commands.
//!
//! Commands return `Result<T, AppError>`; Tauri serialises the error into
//! a stable `{ kind, message }` JSON shape so the frontend can surface it
//! without ever swallowing it.

use std::fmt;

/// Errors that Relay commands can fail with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppError {
    /// The device hostname could not be read.
    Hostname(String),
    /// The controller runtime failed to start or rejected a device command.
    Controller(String),
    /// Anything unexpected.
    Unexpected(String),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hostname(message) => {
                write!(f, "failed to read hostname: {message}")
            }
            Self::Controller(message) => write!(f, "controller error: {message}"),
            Self::Unexpected(message) => write!(f, "unexpected error: {message}"),
        }
    }
}

impl std::error::Error for AppError {}

/// Serialises `AppError` into a stable, JSON-friendly shape for the frontend.
impl serde::Serialize for AppError {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;

        let kind = match self {
            Self::Hostname(_) => "hostname",
            Self::Controller(_) => "controller",
            Self::Unexpected(_) => "unexpected",
        };

        let mut state = serializer.serialize_struct("AppError", 2)?;
        state.serialize_field("kind", kind)?;
        state.serialize_field("message", &self.to_string())?;
        state.end()
    }
}

/// Convenience alias for command results.
pub type Result<T> = std::result::Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_error_serialises_to_kind_and_message() {
        let error = AppError::Hostname("getaddrinfo failed".into());
        let json = serde_json::to_value(&error).expect("serialise AppError");

        assert_eq!(json["kind"], "hostname");
        assert_eq!(
            json["message"],
            "failed to read hostname: getaddrinfo failed"
        );
    }

    #[test]
    fn unexpected_error_serialises_with_unexpected_kind() {
        let error = AppError::Unexpected("disk on fire".into());
        let json = serde_json::to_value(&error).expect("serialise AppError");

        assert_eq!(json["kind"], "unexpected");
        assert_eq!(json["message"], "unexpected error: disk on fire");
    }

    #[test]
    fn controller_error_serialises_with_controller_kind() {
        let error = AppError::Controller("identity: boom".into());
        let json = serde_json::to_value(&error).expect("serialise AppError");

        assert_eq!(json["kind"], "controller");
        assert_eq!(json["message"], "controller error: identity: boom");
    }
}

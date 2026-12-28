//! Resolve the same selected display after a layout change. A missing or
//! ambiguous identity never falls back to another monitor.
use super::Display;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(super) enum ResolveError {
    #[error("The selected display is disconnected")]
    Unavailable,
    #[error("The selected display identity is ambiguous. Select the display again.")]
    Ambiguous,
    #[error("The display changed and has no stable identity. Select it again.")]
    Unstable,
}

fn same_display(a: &Display, b: &Display) -> bool {
    a.id == b.id && a.name == b.name && a.size == b.size && a.bounds == b.bounds
}

/// Compare geometry independent of enumeration order.
pub(super) fn same_layout(expected: &[Display], actual: &[Display]) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .all(|old| actual.iter().any(|new| same_display(old, new)))
}

pub(super) fn resolve_with(
    original: &Display,
    key: Option<&str>,
    current: &[Display],
    identity: impl Fn(&Display) -> Option<String>,
) -> Result<Display, ResolveError> {
    let Some(key) = key else {
        return current
            .iter()
            .find(|display| same_display(original, display))
            .cloned()
            .ok_or(ResolveError::Unstable);
    };
    let mut matches = current
        .iter()
        .filter(|display| identity(display).as_deref() == Some(key));
    let selected = matches.next().ok_or(ResolveError::Unavailable)?;
    if matches.next().is_some() {
        return Err(ResolveError::Ambiguous);
    }
    Ok(selected.clone())
}

pub(super) fn still_selected(display: &Display, key: Option<&str>, current: &[Display]) -> bool {
    let Some(selected) = current
        .iter()
        .find(|current| same_display(display, current))
    else {
        return false;
    };
    key.is_none_or(|key| {
        relay_media::display_persistence_key(selected).is_ok_and(|value| value == key)
    })
}

pub(super) fn unchanged_now(expected: &[Display], selected: &Display, key: Option<&str>) -> bool {
    relay_media::enumerate_displays().is_ok_and(|current| {
        same_layout(expected, &current) && still_selected(selected, key, &current)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use relay_media::{DisplayId, Rect, Size};

    fn display(id: &str, name: &str, width: u32) -> Display {
        Display {
            id: DisplayId(id.into()),
            name: name.into(),
            size: Size {
                width,
                height: 1080,
            },
            bounds: Rect {
                x: 0,
                y: 0,
                width,
                height: 1080,
            },
            refresh_hz: None,
            adapter: "test".into(),
        }
    }

    fn key(display: &Display) -> Option<String> {
        Some(display.name.clone())
    }

    #[test]
    fn layout_comparison_detects_geometry_and_identity_changes() {
        let a = display("1", "A", 1920);
        let b = display("2", "B", 1280);
        assert!(same_layout(
            &[a.clone(), b.clone()],
            &[b.clone(), a.clone()]
        ));
        assert!(!same_layout(
            &[a.clone(), b.clone()],
            std::slice::from_ref(&a)
        ));
        assert!(!same_layout(
            std::slice::from_ref(&a),
            &[display("1", "A", 2560)]
        ));
        assert!(!same_layout(&[a], &[display("1", "B", 1920)]));
    }

    #[test]
    fn resolves_only_the_same_monitor_after_a_resize_or_id_change() {
        let original = display("1", "A", 1920);
        let resized = display("9", "A", 2560);
        let other = display("1", "B", 1920);
        let resolved =
            resolve_with(&original, Some("A"), &[other.clone(), resized.clone()], key).unwrap();
        assert_eq!(resolved.id, resized.id);
        assert_eq!(resolved.size, resized.size);
        assert!(matches!(
            resolve_with(&original, Some("A"), &[other], key),
            Err(ResolveError::Unavailable)
        ));
        assert!(matches!(
            resolve_with(&original, Some("A"), &[original.clone(), resized], key),
            Err(ResolveError::Ambiguous)
        ));
    }

    #[test]
    fn missing_stable_identity_never_authorizes_a_changed_display() {
        let original = display("1", "A", 1920);
        assert!(resolve_with(&original, None, std::slice::from_ref(&original), key).is_ok());
        assert!(matches!(
            resolve_with(&original, None, &[display("1", "A", 2560)], key),
            Err(ResolveError::Unstable)
        ));
    }
}

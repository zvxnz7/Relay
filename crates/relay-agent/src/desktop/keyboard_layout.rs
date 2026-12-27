//! Optional controller-side letter-position mapping for common layouts.
//! Symbols and the number row still follow the host's active keyboard layout.
use relay_input::{InputEvent, InputKind, KeyCode};
use serde::{Deserialize, Serialize};

/// Selected local and remote letter arrangements for a desktop session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyboardMapping {
    #[default]
    Physical,
    QwertyToQwertz,
    QwertzToQwerty,
    QwertyToAzerty,
    AzertyToQwerty,
    QwertzToAzerty,
    AzertyToQwertz,
}

#[derive(Clone, Copy)]
enum Layout {
    Qwerty,
    Qwertz,
    Azerty,
}

// Each permutation is its own inverse. The M and semicolon positions
// exchange places on AZERTY keyboards. Punctuation remains layout dependent.
fn permute(key: KeyCode, layout: Layout) -> KeyCode {
    use KeyCode::*;
    match (layout, key) {
        (Layout::Qwertz, Y) => Z,
        (Layout::Qwertz, Z) => Y,
        (Layout::Azerty, A) => Q,
        (Layout::Azerty, Q) => A,
        (Layout::Azerty, W) => Z,
        (Layout::Azerty, Z) => W,
        (Layout::Azerty, M) => Semicolon,
        (Layout::Azerty, Semicolon) => M,
        _ => key,
    }
}

impl KeyboardMapping {
    fn key(self, key: KeyCode) -> KeyCode {
        use KeyboardMapping::*;
        use Layout::*;
        let (source, target) = match self {
            Physical => return key,
            QwertyToQwertz => (Qwerty, Qwertz),
            QwertzToQwerty => (Qwertz, Qwerty),
            QwertyToAzerty => (Qwerty, Azerty),
            AzertyToQwerty => (Azerty, Qwerty),
            QwertzToAzerty => (Qwertz, Azerty),
            AzertyToQwertz => (Azerty, Qwertz),
        };
        permute(permute(key, source), target)
    }

    pub(super) fn event(self, mut event: InputEvent) -> InputEvent {
        event.kind = match event.kind {
            InputKind::Key { key, state } => InputKind::Key {
                key: self.key(key),
                state,
            },
            InputKind::KeyRepeat(key) => InputKind::KeyRepeat(self.key(key)),
            other => other,
        };
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use relay_input::State;

    #[test]
    fn letter_positions_and_inverse_mappings_are_consistent() {
        use KeyboardMapping::*;
        assert_eq!(QwertyToQwertz.key(KeyCode::Y), KeyCode::Z);
        assert_eq!(QwertyToAzerty.key(KeyCode::A), KeyCode::Q);
        assert_eq!(QwertyToAzerty.key(KeyCode::M), KeyCode::Semicolon);
        assert_eq!(QwertzToAzerty.key(KeyCode::Z), KeyCode::Y);
        for (forward, reverse) in [
            (Physical, Physical),
            (QwertyToQwertz, QwertzToQwerty),
            (QwertyToAzerty, AzertyToQwerty),
            (QwertzToAzerty, AzertyToQwertz),
        ] {
            for &key in KeyCode::ALL {
                assert_eq!(reverse.key(forward.key(key)), key);
            }
        }
    }

    #[test]
    fn key_down_up_and_repeat_use_the_same_mapping() {
        let event = |kind| InputEvent {
            sequence: 7,
            timestamp_us: 12,
            kind,
        };
        let mapping = KeyboardMapping::QwertyToQwertz;
        for state in [State::Down, State::Up] {
            assert_eq!(
                mapping
                    .event(event(InputKind::Key {
                        key: KeyCode::Y,
                        state
                    }))
                    .kind,
                InputKind::Key {
                    key: KeyCode::Z,
                    state
                }
            );
        }
        assert_eq!(
            mapping.event(event(InputKind::KeyRepeat(KeyCode::Y))).kind,
            InputKind::KeyRepeat(KeyCode::Z)
        );
        let movement = InputKind::Relative { dx: 4, dy: -2 };
        assert_eq!(mapping.event(event(movement)).kind, movement);
    }
}

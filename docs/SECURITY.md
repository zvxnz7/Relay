# SECURITY.md — Relay security model

Relay is a personal, LAN-only tool, but it grants one machine control over
another. The security bar is therefore "remote-control grade", even without
a cloud in the middle.

## Principles

1. **Local-first.** No cloud services, no accounts, no telemetry. Device
   data never leaves the LAN unless the user moves it.
2. **Authenticated pairing before access.** No device can be controlled
   until it has explicitly paired. Pairing requires confirmation on both
   ends (out-of-band), so a rogue device on the LAN cannot silently attach.
3. **Encrypted everything.** All device communications run over TLS 1.3
   (via QUIC). No plaintext control channels, ever.
4. **No unauthenticated control endpoints.** Every command/message that can
   affect a device requires an authenticated, paired session context.
5. **Least privilege.** Tauri capabilities, CSP and future platform
   permissions are added only when a feature needs them.
6. **Honest errors.** Failures surface as `AppError { kind, message }` and
   are shown to the user; security-relevant failures are never silent.

## Pairing (planned, M1)

- Each device generates a stable identity key pair at first run; the public
  key is advertised via mDNS alongside the device ID.
- Pairing flow: controller initiates → target shows a confirmation (and/or
  both show a matching short code) → user confirms → both sides derive and
  store per-device secrets.
- Secrets are stored per device in the local database; OS keyring storage
  (Windows Credential Manager / libsecret) is an open decision (see
  docs/ARCHITECTURE.md open questions) and must be resolved before pairing
  keys ship.
- Revocation: unpairing removes the device secret immediately; the target
  drops the session on next message.

## Transport (planned, M1)

- QUIC with TLS 1.3 (rustls) — multiplexed streams for control, input,
  video, files and clipboard over one authenticated connection per device.
- Connection setup re-authenticates the device key; a resumed-but-unpaired
  connection grants nothing.
- No custom cryptography: rustls + the platform's QUIC implementation only.

## Application security (implemented, M0)

- **CSP** (`src-tauri/tauri.conf.json`): `default-src 'self'` with narrow
  allowances for inline styles, self-hosted fonts/images and the Tauri IPC
  - Vite HMR endpoints. Must be widened deliberately, feature by feature.
- **Capabilities** (`src-tauri/capabilities/default.json`): the main window
  can enumerate attached monitors. The default build has no opener plugin,
  device commands or discovery runtime. The experimental device code is
  unreviewed and excluded from normal launches.
- **No remote surface yet:** the default app exposes read-only app_info and
  native_report commands. The latter enumerates displays and checks geometry
  and size limits. It never activates capture, injection or clipboard access.
- **Firewall rule:** Relay may need inbound LAN ports (mDNS 5353, QUIC
  port). Firewall changes require explicit user approval — Relay will
  propose, never apply silently.

## Data at rest (planned)

- SQLite database on the controller machine holds device records, pairings,
  monitor assignments, shortcuts and settings.
- File transfers and shared libraries write only to user-chosen folders.
- Clipboard history (when implemented) is stored locally and can be capped
  or cleared by the user.

## Threat model summary (LAN-focused)

| Threat                            | Mitigation                                                 |
| --------------------------------- | ---------------------------------------------------------- |
| Rogue device on LAN               | Out-of-band pairing confirmation; per-device keys          |
| Eavesdropping / MITM              | TLS 1.3 via QUIC on every device connection                |
| Unauthenticated command injection | Session context required; no bare endpoints                |
| Webview XSS → IPC abuse           | CSP + least-privilege capabilities; Tauri IPC allow-list   |
| Lost/stolen controller            | Local secrets + future OS keyring; unpair from target side |
| Accidental remote control         | Emergency shortcut restores local input instantly (M2)     |

## Rules for contributors

- Never add a Tauri permission or CSP source without a reason; note it in
  the commit.
- Never disable or weaken a security feature to make a feature work —
  ask first.
- Never log secrets (keys, pairing codes) at default log levels.
- New commands must state their auth requirements in doc comments.

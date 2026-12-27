# SECURITY.md — Relay security model

Relay is a personal, direct-connection tool, and it grants one machine control over
another. The security bar is therefore "remote-control grade", even without
a cloud in the middle.

## Principles

1. **Local-first.** No cloud services, no accounts, no telemetry. Sessions
   connect directly to the IP address supplied by the user.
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

## Desktop session authorization

- Each session uses a fresh identity. Both users exchange the full
  fingerprints through a trusted channel and enter the other fingerprint
  before connecting. The host rejects other identities. Verify the host
  fingerprint on the controller as well.
- Input, clipboard and file permissions are granted only when enabled at
  both endpoints. Stopping the session ends access. Persistent pairing and
  automatic discovery are separate, unfinished features.
- QUIC with TLS 1.3 (quinn and rustls) carries control, video, clipboard and
  files over separate streams. No custom cryptography is used.
- Windows input routing includes Ctrl+Alt+Shift+F12 for emergency release.
  Linux can host X11 input but cannot safely suppress input as a viewer.

## Application security

- **CSP** (`src-tauri/tauri.conf.json`): `default-src 'self'` with narrow
  allowances for inline styles, self-hosted fonts/images and the Tauri IPC
  - Vite HMR endpoints. Must be widened deliberately, feature by feature.
- **Capabilities** (`src-tauri/capabilities/default.json`): the main window
  can enumerate monitors and use local session commands. Capture, input and
  clipboard access start only after explicit session authorization.
- **Firewall:** direct connections require a reachable UDP port. Relay never
  changes firewall settings automatically. Changes require user approval.

## Data at rest

- Desktop session identities are temporary. Received files are written to
  `~/Relay Inbox` with unique names. Persistent device storage and shared
  libraries remain planned.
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

## Headless Linux sessions

The Linux `headless` command starts Xvfb with an Xauthority cookie and TCP
listening disabled. It creates a terminal under the account running the agent.
The host requires the controller's full fingerprint and the controller must
verify the host fingerprint through a trusted channel. Permissions for input,
clipboard and files are enabled independently for the session.

Remote keyboard control grants the controller shell access as that account.
The virtual display provides display separation and does not isolate the
filesystem or processes. Run the agent under a dedicated unprivileged account
when testing. Firewall changes require explicit approval.

## Rules for contributors

- Never add a Tauri permission or CSP source without a reason; note it in
  the commit.
- Never disable or weaken a security feature to make a feature work —
  ask first.
- Never log secrets (keys, pairing codes) at default log levels.
- New commands must state their auth requirements in doc comments.

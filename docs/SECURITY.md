# SECURITY.md — Relay security model

Relay is a personal, direct-connection tool, and it grants one machine control over
another. The security bar is therefore "remote-control grade", even without
a cloud in the middle.

## Principles

1. **Local-first.** LAN sessions connect directly. Internet sessions may use
   an explicitly configured self-hosted relay. No public service is selected
   automatically.
2. **Authenticated pairing before access.** No device can be controlled
   until it has explicitly paired. A host can issue a private one-use
   invitation or approve a matching out-of-band comparison code.
3. **Encrypted everything.** All device communications run over TLS 1.3
   (via QUIC). No plaintext control channels, ever.
4. **No unauthenticated control endpoints.** Every command/message that can
   affect a device requires an authenticated, paired session context.
5. **Least privilege.** Tauri capabilities, CSP and future platform
   permissions are added only when a feature needs them.
6. **Honest errors.** Failures surface as `AppError { kind, message }` and
   are shown to the user; security-relevant failures are never silent.

## Desktop session authorization

- Each role has a persistent private key and certificate. For comparison
  pairing, both endpoints explicitly approve the same six-digit code. For
  invitation pairing, the host generates a random 256-bit one-use token and
  the controller verifies the invitation's host fingerprint before sending
  the token over TLS. The host stores only its hash, consumes it atomically,
  and pins the controller certificate. Invitations expire after 24 hours and
  can be revoked. Share them through a trusted private channel. Discovery
  advertisements are untrusted hints.
- Discovery accepts only 64-character hexadecimal fingerprints, bounds display
  fields and retains at most 256 devices. Invalid or unusable endpoints are
  discarded. A discovery claim never grants trust.
- The code includes the TLS 1.3 exporter channel binding defined by
  [RFC 9266](https://www.rfc-editor.org/rfc/rfc9266). Protocol version 3
  retains TLS-bound version 2 pairings. Version 1 records require fresh pairing.
  Peer-supplied nonces do
  not influence the code. Each pairing uses a fresh TLS connection, which
  closes after approval.
- Both endpoints require saved trust before a desktop session starts.
  Trusted sessions compare the complete saved certificate.
  Revocation ends an active session when the next trust check runs, normally
  within two seconds. Re-pairing requires a new comparison and approval.
- Input, clipboard, file, system-audio and microphone permissions are granted only when enabled at
  both endpoints. Stopping the session ends access.
- The optional repeat-connections setting keeps the selected display available
  only to the explicitly selected paired controller. It ends when sharing is
  stopped or Relay closes. Certificate checks and trust revocation remain active.
- System audio can include private calls or notifications. Microphone
  forwarding opens the controller's selected input only after both endpoints
  grant it. Both permissions are off by default and cannot be combined.
- QUIC with TLS 1.3 (quinn and rustls) carries control, video, clipboard, files
  and audio over separate streams. No custom cryptography is used.
- Unauthenticated connections have bounded concurrency, handshake timeouts
  and global and per-source admission limits.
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

- Identity documents contain private keys in the user's Relay configuration
  directory. Unix permissions are restricted to the owner. Windows identity
  files receive an owner and SYSTEM DACL before key material is written. Protect the
  account and its configuration backups. Trust and pairing records are stored
  in the same role-specific directories.
- Received files are written to `~/Relay Inbox` with unique names. Shared
  libraries are read-only and configured locally. Their absolute paths are
  never sent to the peer. Removing a library revokes subsequent access through
  already-open handles as well as new requests. In-flight operations may finish.
- Copied files require a separate grant on both endpoints. Up to 16 regular
  files can be offered as a batch. The receiving host requests local paste
  confirmation before requesting any file contents. A missing, dismissed or
  timed-out dialog declines the offer. Received files are verified before being
  placed on the native clipboard. Relay Inbox is excluded from forwarding to
  prevent loops.
- Direct transfers retain a local checkpoint for up to seven days. The
  authenticated peer, filename, size, full hash and checkpoint prefix are
  checked before resuming. Partial files are never opened automatically.
- Native drag-out is restricted to regular files downloaded by the current
  Relay process into Relay Inbox. Paths are rechecked before a drag begins.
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
listening disabled. It creates a terminal or an explicitly selected application
under the account running the agent. Application arguments are passed directly
without shell interpretation and are visible in the process list.
The host requires a paired controller. Compare the code on the Windows
controller and in the host's local approval terminal before approving.
Permissions for input, clipboard and files are enabled independently for the
session. The opt-in `--one-use` mode is reserved for isolated compatibility
tests and requires an out-of-band full fingerprint exchange.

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

## Management permissions

Pairing alone grants no management access. The host locally grants metrics,
shell, power, process listing, process termination and Linux service permissions
independently. The agent checks
trust and policy on each request and while a shell is open. Shell access runs
as the agent account and can execute arbitrary commands. Windows terminals
use a kill-on-close job. Linux terminals hang up the shell's process group
and close the PTY, but detached descendants may survive. Terminal sessions
expire after 15 minutes.

Process termination requires a creation token and targets the same native
process handle or pidfd after verification. Linux systems without pidfd support
reject termination. Scheduled power actions recheck the peer's current trust
and power grant before execution. They are held in memory and disappear when
the agent stops.

Power and service operations use the host account's existing OS permissions.
Relay never elevates privileges or requests a sudo password. Wake-on-LAN sends
a magic packet to the address explicitly entered by the local user.

## Recovery

Interrupted desktop sessions release input before bounded reconnection.
Each new connection checks the pinned identity and negotiates permissions
again. Emergency release and explicit stops end the session. Queued file
requests are discarded on interruption.

## Background services

Login startup and tray operation are opt-in. Opening Relay starts the pairing
listener and advertises the host via mDNS unless explicitly paused. The
default bind is all IPv4 interfaces on UDP 51820. Discovery conveys no trust.
Compare the codes on both machines. Only the explicit pair-and-share action
can add unattended access during code pairing. Stopping the listener does
not revoke existing screen grants. Disable those separately in Devices.
Remembered access is restricted to the paired certificate, selected display
and selected permissions. The user can revoke it in Devices or stop sharing.
It only operates while Relay runs in the interactive user session.

The Windows service and Linux system unit run with a dedicated low-privilege
account and permit only locally granted read-only metrics. They cannot access
an interactive desktop, terminal, power controls or process management.
Provision the data directory with restrictive OS permissions before starting
the service. Pair and grant permissions using the service account and its
data directory. The Linux user unit runs with the user's existing permissions.
See [INSTALLATION.md](INSTALLATION.md) for deployment details.

## Desktop updates

Configured release builds use the Tauri updater with an embedded public key,
HTTPS GitHub release URLs and mandatory signed-version verification. The
private signing key stays outside the repository. Development and unconfigured
builds make no update requests. Installation is blocked during active desktop
sessions, terminals and hosting. See [UPDATES.md](UPDATES.md).

## Advanced administration

Server inventory and control are separate, default-denied host grants.
Container terminals also require shell permission and recheck both grants while open.
Typed operations validate identifiers and require confirmation for changes.
Docker access and scheduled task execution can carry substantial privileges.
Relay uses the host account's existing permissions and never elevates.
Host-configured shortcuts execute fixed programs and arguments directly.
Protect the local configuration from untrusted writers.
See [ADMINISTRATION.md](ADMINISTRATION.md) for limits and local data storage.

## Session consent and temporary files

Changing the selected peer or switching between hosting and viewing clears
pending permission selections and connection credentials in the desktop interface.
Gamepad forwarding is separately authorized and limited to one session. A
gamepad-only session can be ended from Relay without using the keyboard
capture shortcut.

Incoming file stages are removed when a transfer is abandoned. Desktop
receivers retain a stage only after saving a verified, peer-bound checkpoint
for explicit resume. Mobile controllers recheck the pinned certificate and
local trust during connection setup and active sessions.
Mobile native commands and media reads are scoped to the session that issued
them. Canceled mobile uploads remove their private staged copies.

Self-hosted internet routing uses an owner-restricted key per listening port in
the local Relay data directory. The routing identity only locates a tunnel.
The inner connection still requires the pinned Relay certificate and host
authorization. Keep routing keys as private as the device identity.

When a display layout changes, Relay releases local input before resolving the
saved monitor identity and negotiating a new session. A missing or ambiguous
identity requires a new selection. An emergency stop prevents automatic
reconnection even if a layout change occurs at the same time.

Stopping or revoking a remembered share uses the saved monitor identity and
the active peer. Revocation stops the affected peer's host sessions when a
monitor identity cannot be matched safely. Stopping a session without a known
identity clears the affected saved access conservatively. Saved listener intent
is restored before the background maintenance loop starts so an immediate stop
cannot re-arm it.

Management requests, active terminals and scheduled power operations recheck
the certificate originally authenticated for the session. A changed pin,
revoked grant or revoked trust prevents a delayed power operation from running.
Power lifecycle tests use an injected fake executor.

The short Relay ID is a nine-digit decimal lookup hint. Pairing and every
subsequent connection still verify the complete pinned certificate. A host must
explicitly grant unattended access to a paired controller. The authenticated
screen catalog returns only that controller's saved shares and is unavailable
to restricted services. Revoking the grant stops and removes those shares.
Only one host screen session can hold the system clipboard synchronization
lease at a time.

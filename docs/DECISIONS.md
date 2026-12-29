# DECISIONS.md — Relay decision log

ADR-style log. Append new entries; never rewrite accepted ones. Statuses:
`accepted` · `proposed` · `superseded by DXXX`.

---

## D001 — Tauri 2 + React + TypeScript + Vite

**Status:** accepted (2026-12-26)

**Decision:** build on Tauri 2 with a React 19 + TypeScript frontend and
Vite 8 tooling.

**Rationale:** required by the product brief; Tauri gives a small,
fast desktop shell with a Rust backend that can later host Tokio-based
networking, capture and encoding without a separate service process.
React/shadcn/ui provides the fastest path to a genuinely premium UI.

**Alternatives considered:** Electron (heavier, JS-only backend), native
WinUI 3 (Windows-only, slower iteration), Flutter desktop (weak webview
integration for streaming UI).

## D002 — Tailwind CSS 4 + shadcn/ui (Radix, Nova preset) + Lucide

**Status:** accepted (2026-12-26)

**Decision:** Tailwind v4 with CSS-variable design tokens; shadcn/ui
components vendored from the Radix-based "Nova" preset; Lucide icons.

**Rationale:** shadcn components are copied into the repo (no runtime
dependency lock-in), fully themeable through our own tokens, and the Nova
preset matches the intended aesthetic. Tailwind v4's CSS-first config keeps
tokens in one file (`src/styles/globals.css`).

**Alternatives considered:** handwritten CSS (slower, less consistent),
styled-components (runtime cost, declining momentum), MUI (heavy, less
"desktop" feel).

## D003 — HashRouter for in-app routing

**Status:** accepted (2026-12-26)

**Decision:** navigation uses `react-router-dom` `HashRouter`.

**Rationale:** inside the Tauri webview, deep links resolve against the
bundled asset origin; hash routing avoids 404s on reload/deep-link without
extra server configuration, while still giving real route state, back/forward
history and testable URLs.

**Alternatives considered:** MemoryRouter (loses URL persistence),
state-only navigation (no deep links), BrowserRouter (works in dev, breaks
on reload in production webview).

## D004 — Theming via next-themes; Zustand reserved for app state

**Status:** accepted (2026-12-26)

**Decision:** `next-themes` (class strategy, dark default, system support)
owns appearance; Zustand is the designated state library for upcoming
device/session milestones.

**Rationale:** next-themes solves persistence + system following + no-flash
in a few lines and is already integrated with shadcn. Zustand is kept as a
dependency because the brief mandates it and M1+ needs a store for devices
and sessions; it is intentionally not used yet rather than used trivially.

**Alternatives considered:** hand-rolled theme context (more code, same
result), Redux Toolkit (heavier than needed).

## D005 — Bundled Geist Variable font (offline typography)

**Status:** accepted (2026-12-26)

**Decision:** ship `@fontsource-variable/geist` with the app; system font
stack as fallback.

**Rationale:** local-first means no CDN fetches; a bundled variable font
guarantees consistent professional typography offline and across themes.

**Alternatives considered:** system fonts only (inconsistent across OSes),
Inter (equally good; Geist chosen with the shadcn Nova preset).

## D006 — Rust module layout: commands/, error.rs, lib.rs run()

**Status:** accepted (2026-12-26)

**Decision:** Tauri commands grouped by domain under `src/commands/`; a
shared `AppError` serialised as `{ kind, message }`; `lib.rs::run()` as the
single entry point used by both the binary and future mobile entry.

**Rationale:** keeps the backend modular as domains (discovery, transport,
streaming, power) arrive; a stable error wire format lets the frontend
render real failures instead of generic ones.

## D007 — First backend command: `app_info`

**Status:** accepted (2026-12-26)

**Decision:** implement a read-only `app_info` command (name, version, OS
family, arch, hostname) as the first real IPC feature.

**Rationale:** proves the complete Rust → IPC → typed hook → UI path
including loading/error states, and gives Overview/Settings honest data.
OS _version_ is deliberately deferred to M5 (`sysinfo`) rather than faked
with platform-specific code now.

## D008 — Planned: mDNS via mdns-sd, transport via QUIC (quinn/rustls)

**Status:** proposed (to validate in M1)

**Decision (pending validation):** `mdns-sd` for discovery; `quinn` +
rustls for the encrypted, authenticated device channel; SQLite via
`rusqlite` (default lean) for persistence.

**Rationale:** all pure-Rust, actively maintained, no system dependencies;
QUIC provides TLS 1.3 + multiplexing + low-latency datagrams in one stack,
satisfying "encrypt device communications" without custom crypto.

**Validation required:** mDNS behaviour under Windows Firewall and avahi on
Ubuntu; quinn throughput/latency on the target LAN.

## D009 — Planned: streaming transport undecided (QUIC datagrams vs WebRTC)

**Status:** proposed (validate in M2)

**Decision (pending):** prefer raw QUIC datagrams for LAN streaming
(simpler, no ICE/signalling, LAN-only threat model); keep WebRTC
(`str0m`/`webrtc-rs`) as fallback if congestion control over Wi-Fi proves
necessary. No custom codec either way — platform hardware encoders
(Media Foundation / VAAPI / VideoToolbox).

## D010 — Quality tooling: ESLint flat + Prettier; Vitest + RTL; cargo fmt/clippy

**Status:** accepted (2026-12-26)

**Decision:** ESLint 10 flat config (typescript-eslint, react-hooks,
react-refresh), Prettier for formatting, Vitest + Testing Library (jsdom)
for frontend tests, rustfmt + clippy + `cargo test` for Rust.

**Rationale:** matches the current ecosystem defaults for Vite + React +
Tauri projects; `npm run check` aggregates frontend gates.

## D011 — Version single-sourced from package.json

**Status:** accepted (2026-12-26)

**Decision:** the frontend version badge is injected at build time from
`package.json` via Vite `define` (`__APP_VERSION__`); the Rust side uses
`CARGO_PKG_VERSION`. Both are 0.1.0 and must be bumped together.

**Rationale:** one obvious source for the UI; Cargo stays authoritative for
the binary. A shared bump script may replace this if drift appears.

## D012 — Standalone native input and monitor routing

**Status:** accepted for the input engine (2026-12-26)

**Decision:** keep input in an independent Rust crate that reuses the media
engine's display geometry. Use Windows low-level hooks for opt-in suppression
and SendInput for injection. Use XInput2 and XTest for passive X11 capture and
injection. Defer Wayland access to compositor-mediated portal and libei
integration.

**Rationale:** a pure routing state machine and bounded native queues keep
input independent of the authenticated transport. Explicit activation,
emergency release and endpoint leases limit the impact of session failures.
X11 suppression is unavailable, and live Windows suppression still needs
interactive validation.

## Foundation follow-up — Local startup by default

The root Cargo workspace defaults to the desktop package. The unfinished
device bridge and controller dependencies require the experimental-devices
feature so normal launches cannot start discovery or create pairing state.
The window only needs monitor enumeration. Remove unused plugin permissions
and review future permissions alongside the UI that consumes them.

## D013 — One desktop workspace

Relay includes the media, input, rendering, file and clipboard crates as
local dependencies on Windows and Linux. A read-only native report uses
their APIs without starting remote services. Native FFmpeg stays opt-in
for the renderer demo so the desktop build needs no FFmpeg SDK.

## D014 — Direct foreground desktop sessions

**Status:** accepted for Task 006 (2026-12-27)

**Decision:** use a fresh identity per session and exchange full fingerprints
through a trusted channel. Pin both peers before granting access. Carry video,
input, clipboard and files on separate QUIC streams. Use the existing native
engines and probe FFmpeg encoders before choosing a fallback.

**Rationale:** direct IP and VPN connections work without discovery, an
account service or durable pairing. A private Xvfb terminal makes a screenless
Linux host usable while preserving explicit session permissions. Persistent
pairing and concurrent monitor sessions need separate work.

## D015 — Persistent pairing for foreground desktop sessions

**Status:** accepted for Task 008 (2026-12-27)

**Decision:** use the existing role-specific identities and trust stores for
desktop authorization. Browse and advertise through mDNS, with direct IP entry
as a fallback. Keep the pairing endpoint separate from the desktop endpoint.
Require code comparison and approval on both sides. Store trust and pending
requests in locked, atomically replaced JSON files.

**Rationale:** this integrates the existing QUIC pairing protocol with the
foreground desktop workflow while keeping session consent explicit. Saved
manual addresses take precedence over discovery. Revocation is checked during
active sessions. SQLite and background startup remain future decisions.

## D016 — Bind pairing codes to the TLS session

**Status:** accepted for Task 008 (2026-12-27)

**Decision:** protocol version 2 derives the comparison code from the peer
identities and the RFC 9266 TLS exporter channel binding. Peer-supplied
nonces do not affect the code. Pairing closes its TLS connection afterward.
Older trust records remain on disk but require fresh pairing.

**Rationale:** a peer could vary a supplied nonce to search for a matching
six-digit code. Binding the comparison to the TLS session prevents that
offline nonce search.

## D017 — Reconcile the media worktree

**Status:** accepted (2026-12-27)

**Decision:** retain the unified workspace implementation of the file and
clipboard engines, and merge the media branch history. Carry forward its
low-bandwidth scheduling and duration fixes with their regression test.

**Rationale:** the feature's engine commits were previously integrated into
the workspace and subsequently extended. Replacing the workspace with the
older branch would discard those integrations. Scoped file access and
explicit clipboard synchronization remain required.

## D018 — One input hook for concurrent views

**Status:** accepted (2026-12-27)

**Decision:** assign each controller view to one physical display and route
all views through a single native input capture. Release remote input before
rebuilding the hook when the set of views changes. Keep sharing exclusive.

**Rationale:** independent global hooks can compete for suppression and leave
keys held on a remote machine. A single router owns the physical layout,
tracks each target and closes the affected sessions on input failure.

## D019 — Scope file access and checkpoint direct transfers

**Status:** accepted for Task 012 (2026-12-27)

**Decision:** expose only locally selected read-only library roots. Bind
direct-transfer checkpoints to the authenticated peer and file digest. Require
separate consent for copied-file synchronization.

**Rationale:** pairing alone should not grant filesystem access. Verified
prefixes allow interrupted transfers to resume while preserving integrity.
Separate clipboard consent makes automatic file disclosure explicit.

## D020 — Grant management capabilities on the host

**Status:** accepted for Task 013 (2026-12-27)

**Decision:** route management over the existing authenticated agent endpoint.
Store per-controller grants locally and require separate permissions for metrics,
shell, power and service management. Use system tools with fixed arguments for
power and Linux services.

**Rationale:** pairing establishes identity and should not implicitly authorize
shell or power access. A pipe-based shell works on headless Linux and Windows
without requiring a display or an additional listening port.

## D021 — Register Windows switching shortcuts

**Status:** accepted for M6 (2026-12-27)

**Decision:** register configurable next and previous monitor chords through
the Tauri global shortcut plugin. The single Windows input hook performs the
switch and releases the previous target. Reserve Ctrl+Alt+Shift+F12 for
emergency release. Persist the chords locally with atomic replacement.

**Rationale:** one input owner preserves consistent routing across views.
Linux viewer-side suppression remains unsupported.

## D022 — Share displays and drag downloaded files

**Status:** accepted for M6 (2026-12-27)

**Decision:** share each host display on its own UDP port with the same paired
controller. Restrict clipboard and audio to one shared display each. Use the
native drag library for files explicitly downloaded into Relay Inbox.

**Rationale:** distinct endpoints reuse the existing authenticated session
protocol. Downloading before dragging keeps remote file access scoped and
avoids exposing host filesystem paths.

## D023 — Recover interrupted foreground sessions

**Status:** accepted for M6 (2026-12-27)

**Decision:** release input on a stalled or lost session and retry for up to
60 seconds using the same pinned identity and fresh permission negotiation.
Stop on emergency release, explicit cancellation, identity mismatch or
protocol failure. Do not replay queued transfers.

**Rationale:** bounded recovery handles temporary network loss while keeping
the original consent and input-release boundaries intact.

## D024 — Package Windows and Ubuntu builds

**Status:** accepted for M6 (2026-12-27)

**Decision:** produce an unsigned Windows NSIS installer, an Ubuntu desktop
Debian package and a separate foreground-agent Debian package. Record macOS
porting requirements in docs/PLATFORMS.md.

**Rationale:** the packages support the current platforms without installing
services or changing firewall settings. macOS needs native adapters and
hardware validation before it can be offered.

## D025 — Observe Wayland clipboard selection events

**Status** — Accepted for Task 007 validation (2026-12-27)

**Decision** — Use the standard ext and wlr data-control protocols for
Wayland clipboard notifications. Keep clipboard payload access in the existing
native adapter and stop the notification worker when its session ends.

**Rationale** — MIME polling can miss image-only changes with unchanged formats.
Selection events also avoid reading clipboard contents just to detect changes.
The wlr path is tested with a private headless Sway compositor. The ext-only
path is validated with a private virtual KWin 6.7.4 session.

## D026 — Approve panel drops at the receiving endpoint

**Status** — Accepted for Task 007 (2026-12-27)

**Decision** — Resolve native drops into a `DropOffer` and require local
approval and a matching authenticated source, destination and writable share
before creating the transfer receiver. Keep the native panel host standalone.

**Rationale** — The same receiver can serve local copies and future transport
adapters without granting access based on a remote UI request alone.

## D027 — Authorize controller-mediated drops at the destination

**Status** — Accepted for Task 007 (2026-12-27)

**Decision** — Direct drops bind the manifest source to the authenticated
connection. Controller-mediated drops require a locally allowed controller,
its current share grant and local user approval. The source identity in a
relayed manifest is an assertion by the authenticated controller.

**Rationale** — Remote devices may each authenticate only to the controller.
The controller must authenticate the source and validate its manifest before
forwarding. The destination retains authority over its own filesystem.

## D028 - Confirm clipboard file retrieval at the receiver

**Status** - Accepted for Task 007 validation (2026-12-27)

**Decision** - Require a local paste decision before the desktop host requests
clipboard file contents. A single decision covers the ordered batch of up to
16 files. Decline unavailable, dismissed and timed-out dialogs. Windows uses a
cancellable native message box. Linux uses Zenity in a graphical session.

**Rationale** - Enabling file sharing permits offers, while each paste still
needs an explicit local action. The receiver checks the peer, manifest and
remaining byte budget before displaying the prompt. Files continue over the
existing authenticated session only after approval.

Require desktop protocol version 5 on both endpoints. Version 4 peers could
otherwise receive clipboard files without the new local approval step.

## D029 - Recheck persisted library authorization on open handles

**Status** - Accepted for Task 007 validation (2026-12-27)

**Decision** - Bind library shares to their persisted IDs and root paths.
Recheck the local library configuration for each operation on an open handle.

**Rationale** - Removing a library must deny subsequent reads in a transfer that
already holds a share. A failed configuration read also denies access.

## D030 - Accept native Windows panel drops through OLE

**Status** - Accepted for Task 007 validation (2026-12-27)

**Decision** - Register an OLE drop target in the standalone Windows panel host
and retain the shell drop handler. Accept copy effects only and resolve paths
within the synthetic panel roots before requesting confirmation.

**Rationale** - The native drag source uses OLE. Shell drop messages alone do
not register an OLE target for that source.

## D031 - Bound and clean up discovery

**Status** - Accepted for Task 008 validation (2026-12-27)

**Decision** - Stop the mDNS daemon and browse worker when their owner drops.
Limit the registry to 256 advertisements and validate claimed fingerprints.
Advertise a specifically bound listener only on its interface. Skip LAN
advertising for loopback listeners.

**Rationale** - Discovery is unauthenticated input. A bounded registry limits
the number of device tasks, and interface selection prevents announcing
unreachable listeners on other networks.

## D032 - Use native terminals and identity-bound process control

**Status** - Accepted for Task 008 (2026-12-27)

**Decision** - Use portable-pty for interactive terminals and separate host
grants for process listing and termination. Bind termination to the process
creation identity. Cache telemetry for one second and recheck power permission
when a scheduled operation runs.

**Rationale** - Native PTYs support interactive programs and terminal resizing.
Process identities reduce the risk of terminating a reused PID. Bounded
sampling and schedules limit background resource use.

## D033 - Limit desktop platforms and plan mobile controllers

**Status** - Accepted (2026-12-27)

**Decision** - Support Windows and Linux desktops. Plan iOS and Android
controller applications and self-hosted internet connectivity in their
respective milestones.

**Rationale** - The project does not include a macOS desktop port. An iOS
controller still needs Apple's supported build toolchain.

## D034 - Separate interactive hosting from boot services

**Status** - Accepted for Task 009 (2026-12-27)

**Decision** - Make login startup and tray operation opt-in. Restore only the
pairing listener. Run boot services under dedicated low-privilege accounts
with read-only metrics grants. Keep desktop capture and input in the
interactive user session.

**Rationale** - A boot service cannot safely control the logged-in Windows
desktop from Session 0. Explicit sharing avoids silently exposing a new
graphical session after restart.

## D035 - Keep package updates explicit

**Status** - Accepted for Task 009 (2026-12-27)

**Decision** - Use the workspace version for desktop and agent packages.
Keep upgrades manual until an authenticated update channel and signing keys
are available. Preserve identity and trust data across uninstall.

**Rationale** - An unsigned automatic updater would introduce a privileged
code delivery path. Package scripts do not install or enable services.

## D036 - Pin complete certificates and retain partial frames

**Status** - Accepted for Task 010 (2026-12-27)

**Decision** - Compare the saved certificate on trusted sessions. Keep
partially read control frames in the connection and limit unauthenticated
connection admission by source and globally.

**Rationale** - A public key alone does not establish an unchanged pinned
certificate. Cancellation of a partial stream read must not shift the next
frame boundary.

## D037 - Use the supported Linux D-Bus dependency graph

**Status** - Accepted for Task 010 (2026-12-27)

**Decision** - Use the current portal and notification libraries on Linux.
Coordinate Linux desktop instances through an owner-only Unix socket and
file lock. Retain the Windows native plugins.

**Rationale** - The older Linux D-Bus graph has a known advisory. Platform
dependency graphs are audited separately because Cargo.lock includes inactive
target dependencies.

## D038 - Use an explicitly configured self-hosted internet relay

**Status** - Accepted for Task 011 (2026-12-27)

**Decision** - Use iroh for path discovery and encrypted datagram forwarding
through a user-operated HTTPS relay. Keep Relay's pinned QUIC/TLS session
inside the tunnel. Prefer a reachable direct address when supplied.

**Rationale** - The relay can observe routing metadata and traffic volume,
while the inner session protects desktop and management contents. Ordinary
LAN operation needs no internet service or external account. Deployment and
NAT behavior still need testing on independent networks.

## D039 - Offer asynchronous pairing and explicit repeat access

**Status** - Accepted for Task 011 (2026-12-27)

**Decision** - Let a host create a 24-hour, one-use invitation. Verify the
host fingerprint before sending its random token over TLS. Store the token
hash and consume it under a file lock. Allow an interactive host to keep a
selected display available to one paired controller until sharing stops.

**Rationale** - Setup and connection can happen at different times. The
invitation is a bearer secret and must be shared privately. Repeat access
retains the host's explicit permission choices and certificate checks.

## D040 - Verify desktop updates against a pinned release key

**Status** - Accepted for signed updates (2026-12-27)

**Decision** - Use the Tauri updater with a build-time GitHub repository and
public key. Require signatures bound to their versions. Download in the
background and install after the user stops active sessions and confirms.
Prepare release drafts only through a manually dispatched workflow.

**Rationale** - Signed artifacts remove manual file copying while protecting
against modified or relabelled releases. Unconfigured builds make no update
requests. The explicit installation step protects active remote sessions.

## D041 - Use Opus for bounded interactive audio

**Status** - Accepted for Task 012 (2026-12-27)

**Decision** - Encode 48 kHz stereo in 20 ms Opus frames on separate QUIC
streams. Use WASAPI loopback on Windows and PulseAudio-compatible utilities on
Linux. Align system audio playout to the presented video clock and adapt the
receiver buffer. Require separate consent for controller microphone forwarding.

**Rationale** - Established codecs and OS audio APIs keep bandwidth bounded.
Audio errors are reported independently so video and input remain available.
Physical audio quality and end-to-end delay still require device testing.

## D042 - Remember explicitly authorized desktop access

**Status** - Accepted for Task 012 (2026-12-27)

**Decision** - Store selected connection settings locally with private file
permissions. Restore only host access explicitly marked for remembering and
recheck the paired identity and display. Allow one-click controller reconnect,
pause and revocation. Never persist relay access tokens.

**Rationale** - Repeated connections should not require simultaneous approval.
Remembering access is a deliberate host grant tied to one paired controller
and selected permissions. It works only while Relay runs in the user session.

## D043 - Separate advanced administration authorization

**Status** - Accepted for Task 013 (2026-12-27)

**Decision** - Use typed administration requests with bounded output and
validated resource identifiers. Require separate, default-denied host read
and control grants for Docker, Compose, services and scheduled tasks. Container terminals also
require terminal permission. Confirm mutations and use the host's OS
permissions without elevation.

**Rationale** - Existing service grants must not silently authorize newly added
operations. Docker and scheduled tasks can have broad effects. Resolve Compose
configuration on the host and keep restricted boot services read-only.

## D044 - Retain TLS-bound pairings across protocol upgrades

**Status** - Accepted for Task 013 (2026-12-27)

**Decision** - Require protocol version 3 for the new administration messages.
Keep existing version 2 TLS-bound trust records and reject version 1 records.
Both peers still negotiate the current wire version.

**Rationale** - Updating both applications should preserve established
certificate pins. Version 1 pairing did not bind the comparison code to the
TLS session and remains ineligible.

## D045 - Resolve saved displays using local monitor identities

**Status** - Accepted for Task 015 (2026-12-27)

**Decision** - Store Windows monitor interface identities and Linux X11 output
names for saved assignments. Resolve them against a fresh enumeration before
starting capture or a controller session. Reject ambiguous or missing matches.
Require users to select and save again for legacy runtime IDs. Keep runtime
capture IDs for active sessions only.

**Rationale** - DXGI adapter LUIDs and X11 resource IDs can change across
restarts. Windows monitor interface paths can change with ports or drivers,
and X11 names identify connectors rather than physical monitors. A missing
identity must never silently select another screen.

## D046 - Negotiate optional gamepad input independently

**Status** - Accepted for Task 015 (2026-12-27)

**Decision** - Keep version 8 desktop offers unchanged. Use version 9 only for
explicit gamepad requests and require both controller and host consent. Lease
the virtual device to the authenticated session and neutralize it on expiry.

**Rationale** - Existing mobile controllers can continue using version 8.
Gamepad access needs its own permission and must end safely when input stops.

## D047 - Reuse the desktop protocol in native mobile controllers

**Status** - Accepted for Task 014 (2026-12-27)

**Decision** - Share Rust identity, pairing and transport code with native
Android and iOS foreground interfaces. Advertise the version 8 H.264 path and
use platform credential storage and hardware decoders.

**Rationale** - Reusing the authenticated protocol reduces divergence while
native adapters provide access to platform media and secure storage APIs.
Android native compilation has passed. iOS builds and device behavior still
require validation.

## D048 - Persist private internet routing identities

**Status** - Accepted for Task 011 follow-up (2026-12-28)

**Decision** - Store an owner-restricted iroh routing key per host listening
port in the existing Relay data directory. Keep the inner TLS identity and
host grants as the authority for access. Use an ephemeral key for one-use
hosts without a persistence directory.

**Rationale** - A restarted host can resolve through the same self-hosted relay
using its saved ticket. Previously issued ephemeral tickets require one
replacement because their routing keys were never stored.

## D049 - Resolve changed displays before reconnecting

**Status** - Accepted for Task 010 follow-up (2026-12-28)

**Decision** - Release input when the layout changes and reconnect through the
existing authenticated handshake after resolving the original monitor identity.
Reject missing or ambiguous identities. Preserve emergency-stop precedence.

**Rationale** - A runtime display ID can change after a mode switch or hotplug.
Using stale geometry risks routing input to the wrong display. X11 output names
identify connectors, so a replacement on the same connector cannot be detected.

## D050 - Bound decoded video backlog

**Status** - Accepted for Task 015 follow-up (2026-12-28)

**Decision** - Retain the latest decoded frame for presentation and preserve
ordering for compressed packets. Reuse the X11 reply allocation for the common
32-bit BGRA layout.

**Rationale** - Older decoded frames add latency and consume substantial memory
at high resolutions. Other X11 pixel formats still use the conversion path.

## D051 - Revoke remembered shares by stable identity

**Status** - Accepted for Task 009 follow-up (2026-12-28)

**Decision** - Capture the active peer and saved monitor identity under the
session lock before stopping or revoking a share. Restore saved host intent
before starting the background maintenance loop.

**Rationale** - Runtime display IDs can be reused after a layout change.
Stopping by an obsolete ID could revoke a different grant. Delayed startup
restoration could also re-arm a listener after the user stopped it.

## D052 - Remember explicitly approved screen access

**Status** - Accepted (2026-12-28)

**Decision** - Use a short fingerprint prefix for discovery and display. Keep
the full certificate pin for authentication. Let a host explicitly grant a
paired controller access to its current screens and expose the saved screen
catalog through the authenticated agent connection. A Windows controller can
cycle the catalog with a native shortcut.

**Rationale** - A local grant makes repeat connections convenient while keeping
the host in control. A short ID can collide and cannot locate a device across
the internet, so ambiguous matches require an address or full fingerprint.

## D053 - Bundle the desktop media runtime

**Status** - Accepted (2026-12-28)

**Decision** - Prepare a checksum-pinned FFmpeg build for Windows and Linux
x64 during desktop packaging. Include its license notices and source revision
information. Prefer a probed hardware encoder and fall back to OpenH264.
Embed the WebView2 offline installer in Windows packages.

**Rationale** - Desktop users should receive the media runtime with Relay.
Release maintainers must review the source and notice requirements of all
linked FFmpeg dependencies before publishing.

## D054 - Recover from unavailable video hardware

**Status** - Accepted (2026-12-28)

**Decision** - On Linux, use VA-API automatically only when the render node is
accessible. Otherwise use software decoding. When an automatically selected
hardware decoder fails, restart in software and replay the bounded current GOP.
Suppress frames already presented during the replay.

**Rationale** - A bundled FFmpeg build can encounter missing driver libraries
even when its generic hardware detection succeeds. A software fallback keeps
headless and unsupported devices usable while retaining hardware acceleration
on supported systems. If the bounded history has overflowed, report the error.

## D055 - Wake video consumers on codec output

Each FFmpeg pipe signals its single consumer after enqueueing a packet or
decoded frame. The consumer drains the queue because notifications may
coalesce. Capture retains its configured rate. The viewer keeps a pinned
network read across wakeups and stops reading under decoder backpressure.
The existing timer still services window events, recovery and timeouts.
No network message or trust decision changes.

## D056 - Keep window input separate from monitor routing

The local viewer stores its mode with the connection. Older records default
to full monitor. A Windows windowed session consumes messages addressed to
its foreground viewer, maps them through the fitted viewport and releases
held input on focus loss. It never registers for monitor-wide suppression.
The host still grants input through the authenticated version 8 handshake.

## Use local frame boundaries and session-scoped scheduling

Keep desktop protocol v8 framing unchanged. Mark complete H.264 access units
only in the local FFmpeg decoder feed. Use a short Windows timer period while
the authenticated session is active, with a matching release on cancellation.
Control stream priority and emergency capture checks remain in place. Prefer
direct hardware H.264 for interactive sessions. Retain the other codecs for
capable peers and constrained paths.

For equal-size Windows BGRA frames without overlays, the swap chain accepts
one direct upload. Keep the existing video processor for scaling and layers.
The bundled FFmpeg executable does not provide in-process shared textures.
Full GPU capture-to-codec integration still needs a compatible redistributable
SDK, packaging checks and adapter fallback tests.

## Desktop workspace and presentation latency

Group secondary tools and collapse the sidebar at narrow widths, following
[Windows navigation guidance](https://learn.microsoft.com/en-us/windows/apps/design/controls/navigationview).
Keep the viewer mode, pairing code and active session exit visible. Short
IDs resolve to full identities. Ambiguous matches require a tile selection.
Entering an address never confirms a pairing comparison.

Use the [DXGI waitable swap chain](https://learn.microsoft.com/en-us/windows/uwp/gaming/reduce-latency-with-dxgi-1-3-swap-chains)
as a readiness check on the shared window and receive loop. Avoid queuing
additional uploads while busy. Change only local FFmpeg framing to reduce
encoder buffering without altering mobile compatibility.

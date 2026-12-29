# TASKS.md — Relay backlog

Statuses: `done` · `ready` (next up) · `planned` · `blocked`.
Ordering rationale lives in docs/ROADMAP.md. Do not start a task without
it being `ready` or explicitly approved.

---

## Task 006 — Foreground remote desktop integration

- [done] Direct, fingerprint-authorized QUIC sessions and native video viewer.
- [done] Per-session input, text/image clipboard and single-file exchange.
- [done] Select a physical monitor for the viewer and route Windows input by
  pointer position. Emergency release is available during routing.
- [done] Linux headless host with a private Xvfb terminal.
- [ ] Validate an interactive Windows-to-Linux session over a reachable UDP
      endpoint and test physical multi-monitor input routing.
- [done] Support simultaneous sessions on multiple monitors.

## Task 007 — Clipboard and file transfer engines

- [done] Add transport-independent clipboard, scoped filesystem, transfer and
  scheduling engines with explicit consent and endpoint authorization.
- [done] Exercise native clipboard behavior in private Windows, Xvfb, headless
  Sway and ext-only KWin environments.
- [done] Measure local Windows and Ubuntu transfers, including 1 GiB and
  2 GiB workloads, and verify sparse-file reads beyond 4 GiB.
- [done] Require local paste approval before retrieving copied file contents.
- [done] Exercise standalone native panel dragging on private Xvfb and Sway.
- [ ] Validate native clipboard and drag-and-drop on physical desktops.
- [ ] Validate Wayland ext-only compositor behavior and standalone native
      drag-and-drop integration when a frontend is supplied.

## M0 — Foundation

- [done] Project scaffold (Tauri 2 + React + TS + Vite)
- [done] Design system: tokens, themes, shadcn/ui, Lucide, typography
- [done] Application shell + navigation (9 pages + not-found)
- [done] Polished empty states for all pages
- [done] Rust command layer + `app_info` + error model
- [done] Testing, linting, formatting (frontend + Rust)
- [done] Documentation set + AGENTS.md
- [done] .gitignore
- [done] Launch verification (`npm run tauri dev`)

## Earlier Task 008 — Device discovery and persistent pairing

- [done] Integrate the mDNS and direct-address controller with the Devices
  page and a foreground pairing service.
- [done] Require matching codes and approval on both endpoints. Persist
  identities and trust across restarts, with explicit revocation.
- [done] Authorize foreground desktop sessions with persistent identities
  and enforce revocation during active sessions.
- [done] Add cross-process trust storage, CLI approval and loopback tests.
- [done] Stop discovery when its owner drops, bound untrusted advertisements,
  and advertise only the bound interface for a specific listener address.
- [ ] Validate discovery and desktop input across physical Windows and Linux
      machines on a reachable network. Obtain approval before firewall changes.

## Task 008 — Remote system management

- [done] Cached system telemetry, adjustable sampling and bounded charts.
- [done] Remote process listing, filtering, sorting and identity-bound termination.
- [done] Native interactive terminals with resizing, shell selection, tabs and
  host-local permission revocation.
- [done] Typed power actions, capability queries and cancellable host-local
  schedules. Actual power transitions require authorized hardware testing.
- [blocked] Validate GPU counters on physical supported hardware and actual
  power transitions. No physical power actions have been authorized.

## Task 009 — Background operation and installation

- [done] Opt-in login startup, tray controls, notifications and bounded host
  recovery. Restore only the pairing listener after application restart.
- [done] Restricted Windows service host and Linux user and system unit sources.
  Boot services permit only explicitly granted read-only metrics.
- [done] Agent package scripts, versioned packaging and installation guide.
- [blocked] Validate actual login startup, Windows service registration and
  clean installer upgrades on dedicated machines. No services were installed
  or standalone packages built in this milestone.
- [blocked] Verify reboot recovery on dedicated hardware. Interactive desktop
  sharing requires explicit selection after login.

## Task 010 — Security and reliability review

- [done] Review trust boundaries and dependencies, pin full certificates, bound
  unauthenticated admission and retain partial frames across cancellation.
- [done] Add dependency auditing, onboarding and user and troubleshooting guides.
- [blocked] Validate physical displays, sustained performance, installation and
  long-duration resource use. Standalone artifacts are deferred. See
  [SECURITY_AUDIT.md](docs/SECURITY_AUDIT.md).

## M1 — Discovery & pairing

- [done] mDNS discovery with direct IP fallback and a QUIC/TLS control channel.
- [done] Authenticated pairing and persistent trust in locked JSON files.
- [done] Devices page with discovery, pairing, approval and revocation.
- [ ] Verify cross-machine mDNS behavior on the target network. SQLite storage
      and macOS validation remain future decisions.

## M2 — Remote desktop streaming

- [done] Foreground H.264 desktop sessions over QUIC, with encoder probing
  and a native viewer.
- [done] Windows input routing and emergency release are integrated.
- [ ] Measure capture latency and validate hardware encoding and input
      routing on physical Windows displays.
- [done] Support simultaneous desktop sessions with one controller input hook.
- [done] Opt-in system-output audio over a separate encrypted stream.

## M3 — Monitors & input flow

- [done] Displays page: interactive physical monitor arrangement.
- [done] Assign a foreground desktop session to one physical monitor.
- [done] Route Windows input by pointer position with emergency release.
- [done] Support multiple host displays on distinct ports with one paired
  controller. Clipboard and audio each use one shared display.
- [ ] Validate physical monitor handoff.

## M4 — Files & clipboard

Single-file exchange and text/image clipboard synchronization are available
in explicitly authorized desktop sessions.

- [done] Remote file explorer for explicitly shared, read-only folders.
- [done] Drag-and-drop transfers with progress and verified resume.
- [done] Shared file libraries with local revocation.
- [done] Shared clipboard for text and images.
- [done] Opt-in clipboard file synchronization, requiring both file and clipboard grants.
- [done] Native drag-out of files downloaded from a shared library.

## M5 — Monitoring, terminal & power

- [done] System metrics: CPU, RAM, disk, available temperature sensors and network.
- [done] Remote line-oriented shell with explicit host grants.
- [done] Authorized shutdown, restart and sleep, plus local Wake-on-LAN.
- [done] Linux Docker and systemd service management with typed actions.

## M6 — Shortcuts, polish & packaging

- [done] Configurable Windows global shortcuts with persisted registration.
- [done] App icons and branding pass.
- [done] Windows NSIS and Ubuntu desktop and foreground agent packages.
- [done] Performance and memory pass, error review and bounded reconnect.
- [done] Windows and Linux desktop scope recorded in docs/PLATFORMS.md.
- [ ] Validate recovery, shortcuts and native dragging on physical hardware.
- [ ] Launch the installed Ubuntu desktop with its WebKitGTK runtime.
      The private package smoke test is available, but the test server lacks an
      installed runtime and its nested namespace cannot start WebKit's sandbox.

## Cross-cutting / backlog ideas (not scheduled)

- [ ] OS keyring integration for pairing secrets.
- [ ] Multi-monitor remote desktop (span) experiments.
- [ ] Internationalisation.
- [done] Signed update checks without analytics. See the GitHub request
  privacy and setup details in docs/UPDATES.md.

## Task 011 — Internet connectivity and asynchronous pairing

- [done] Opt-in self-hosted iroh tunnel with inner pinned TLS, direct-first
  routing, path statistics and RTT-based bitrate adjustment.
- [done] Provide one-use host invitations and optional repeat desktop access
  for one paired controller while Relay remains open.
- [ ] Validate NAT traversal, fallback and migration across independent
      networks, and deploy the documented relay container.

## Signed desktop updates

- [done] Add verified background downloads and installation from Settings.
- [done] Add an explicitly dispatched GitHub draft-release workflow.
- [ ] Configure production signing and validate a published update on both
      platforms. See docs/UPDATES.md.

## Task 012 — Remote audio and remembered access

- [done] Add bounded Opus system audio, adaptive buffering, video alignment,
  device selection, playback controls and measured receiver delay.
- [done] Add separately authorized microphone forwarding and per-session audio.
- [done] Remember explicit host grants and controller settings for one-click
  reconnection, with local revocation and no stored relay access tokens.
- [ ] Validate physical audio devices, hot-plug behavior, perceived quality
      and end-to-end synchronization on Windows and Linux.

## Task 013 — Advanced server administration

- [done] Add typed Docker, Compose, systemd, Windows service and scheduled
  task management with endpoint-side read and control grants.
- [done] Add container terminals, host-configured command shortcuts, device
  groups, dashboards, opt-in metric history and alerts. Headless agents use
  the same local authorization policy.
- [done] List systemd timers and run their host-resolved service on confirmation.
- [ ] Validate mutations on dedicated Docker, systemd and Windows test hosts.
      See docs/ADMINISTRATION.md for permissions and limitations.

## Task 014 — Mobile controllers

- [done] Add native Android and iOS controller sources using the shared Rust
  identity, transport, file and clipboard implementations.
- [done] Add foreground desktop, input, audio, management and secure-storage
  integrations with version 8 desktop compatibility.
- [ ] Validate iOS on its native SDK and both apps on physical devices.
      Android native compilation passed for both supported ABIs. See
      docs/milestones/014-mobile.md.

## Task 015 — Advanced remote desktop

- [done] Add negotiated codecs, streaming profiles, bandwidth allocation,
  persistent display identities and configurable keyboard mappings.
- [done] Add optional, separately authorized gamepad forwarding and
  peer-bound file-drop confirmation. See docs/milestones/015-gamepad.md.
- [ ] Validate sustained GPU streaming, 4K and 120 fps, physical monitor
      handoff, cursor timing and native gamepads. Synthetic NVENC codec round
      trips passed on Windows. Private Linux Xvfb resize and reconnect passed.

## Task 016 — Release polish

- [done] Add localization, accessibility improvements, settings transfer,
  private diagnostics and release documentation.
- [done] Review integrated dependencies and run Windows and isolated Linux
  checks. See docs/milestones/016-dependency-review.md.
- [ ] Complete native mobile builds, signed release setup, installation and
      physical cross-platform validation. Standalone installers remain deferred.

## One-click desktop follow-up

- [done] Add short lookup IDs, a persistent host-local unattended grant,
  authenticated screen discovery, and screen selection.
- [done] Bundle the desktop media runtime and the Windows offline WebView2
  installer. Prepare signed draft release assets and pinned media sources.
- [done] Repair Windows pointer anchoring and add native screen cycling.
- [ ] Validate physical keyboard, mouse, screen switching and capture between
      two computers. Validate signed release installation and updater on both OSes.

## 0.2.0 performance preview

- [done] Decouple video output from capture and presentation polling.
- [done] Show measured sent and presented FPS alongside session controls.
- [ ] Benchmark physical input-to-display latency and sustained frame pacing
      on two Windows PCs. Evaluate GPU surface sharing separately.

## Viewer and device improvements

- [done] Windowed and full-monitor viewing, numeric lookup IDs, trusted device
  cards, physical arrow navigation and synthetic Windows resize validation.
- [ ] Exercise interactive drags, focus transitions and multi-monitor
      switching on a dedicated two-PC Windows setup.

## Pairing and interactive latency

- [done] Combine explicit pairing and persistent desktop approval, remember
  Windows viewer control preferences and reduce decoder buffering.
- [ ] Measure input-to-display latency and motion FPS on two Windows machines
      across several resolutions and network conditions.

- [done] Start pairing with the desktop, present nearby and saved computers
  on Overview and show incoming approval on every page.
- [ ] Verify first-time LAN discovery and one-click reconnect on separate
      Windows desktops with the installed builds.

## Interactive streaming

- [done] Wake input senders on events, reduce H.264 parser delay, adapt
  capture cadence to refresh and bandwidth, and report local stage timing.
- [done] Exercise D3D11 direct upload and encrypted synthetic loopback.
- [ ] Evaluate fully GPU-resident capture and decode with redistributable
      FFmpeg libraries, including fallback on unsupported adapters.
- [done] Remove the extra encoder frame on supported FFmpeg H.264 builds
  and avoid waiting on the Windows swap chain in the live receive loop.
- [done] Simplify desktop navigation and add one field for trusted computer
  lookup and first-time pairing by Relay ID or reachable IP.

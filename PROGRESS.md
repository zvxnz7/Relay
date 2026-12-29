# PROGRESS.md — Relay milestone log

Append-only log of what was built and verified. Newest entries first.

---

## Task 006 — Desktop sessions and headless Linux

- Built the Windows Tauri release without bundling and launched the dev app.
  The Relay window responded.
- Windows FFmpeg synthetic H.264 encode/decode over QUIC passed. Encoder
  probes initialized NVENC, AMF and Media Foundation. QSV failed to initialize.
- Frontend type checking, lint, formatting, 11 tests and production build
  passed. Workspace Rust check, formatting and Clippy passed. The workspace
  test run passed 111 tests with 7 ignored. Desktop-feature tests passed
  5 tests with 3 ignored.
- Built the Linux desktop agent on zvserver. An isolated loopback test used
  the actual headless host and a separate Xvfb viewer. It presented H.264
  video, verified remote pointer movement and a 500,000-byte file, and confirmed
  a clipboard round trip. The repeatable test is
  `python3 scripts/test-headless-linux.py` on Linux.
- The updated Rust source and built agent are in `~/relay-test-headless` on
  zvserver. System packages and firewall rules were left unchanged.
- Windows-to-zvserver connectivity, physical monitor handoff and hardware
  encoding with real capture still need interactive validation. The controller handles
  one session at a time. Linux viewer input suppression and Wayland capture
  remain unsupported.

- Integrated foreground desktop sessions with mutual fingerprint verification,
  video, input, clipboard and single-file exchange through the Tauri UI and
  Linux agent CLI.
- Added `relay-agent headless` on Linux. It starts a private Xvfb display
  and xterm for the session, with explicit permission flags.
- Verified Linux video rendering, file verification and bidirectional
  clipboard exchange between private displays on zvserver. The test sent
  input events through the authenticated channel. Physical Windows-to-Linux
  input routing and firewall access still need independent validation.
- Fixed decoded-frame backpressure and avoided unnecessary X11 resampling
  for matching frame sizes.

## Combined desktop workspace (2026-12-27)

- Integrated the media worktree through commit 23ab2b6 and copied its
  uncommitted file and clipboard source into the main project.
- Consolidated five engines into one Cargo workspace and lockfile. Added
  a read-only compatibility check in Settings. Remote sessions remain off.
- Default native module tests passed on Windows outside the sandbox.
  Interactive capture, input hooks and FFmpeg tests remain opt-in.

## Foundation verification and repairs (2026-12-27)

- Preserved the unfinished device prototype behind an off-by-default Cargo
  feature. Normal launches only register app_info. Removed the opener plugin
  and restricted the main window to monitor enumeration.
- Fixed TypeScript failures, event cleanup, structured IPC errors, display
  list keys and keyboard theme selection. Added navigation, recovery and
  error tests. Included Vite configuration in type checking.
- Excluded workspace build output and isolated unrelated rp-images files
  from Vite scanning and serving. Local HEAD checks returned 200 for the
  application and 403 for the archived HTML page.
- Verified formatting, type checking, ESLint, 9 frontend tests, production
  frontend build, Rust check, Clippy, 5 desktop tests and a responsive
  Windows window via npm run tauri dev. The experimental workspace targets
  passed compilation after fixing a test assertion. No LAN tests were run.
- Follow-up risks include ignored trust removal errors in the prototype,
  a React development warning from next-themes injecting a script, and
  an obsolete local npm python setting. Review tracked rp-images before
  sharing this repository.

## Task 003 — Native input engine (2026-12-26)

- Added the standalone `crates/relay-input` workspace with physical key
  events, monitor routing, native Windows and X11 adapters, bounded injection
  and capture queues, emergency release and lease-based recovery.
- Reused the media engine's display types and enumeration. Added a standalone
  demo, integration guidance and tests.
- Windows passed formatting, Clippy and 15 automated tests. A short passive
  hook test passed. Live suppression and SendInput still need an interactive
  validation session.
- Ubuntu 24.04 on `zvserver` passed formatting, compilation, Clippy and
  15 automated tests. A private Xvfb test verified XTest injection and
  XInput2 feedback filtering.
- Wayland input, physical Ubuntu desktop validation and application and
  authenticated transport integration remain open.

## v0.1.0 — Project foundation (2026-12-26) — COMPLETE

### Delivered

- **Toolchain verified:** Node 22, npm 12, Rust 1.101 (x86_64-pc-windows-msvc),
  Git 2.47, WebView2 runtime present.
- **Scaffold:** Tauri 2 + React 19 + TypeScript + Vite 8, restructured into a
  modular layout (`src/components`, `src/pages`, `src/lib`, `src/hooks`,
  `src/styles`, `src/__tests__`; `src-tauri/src/commands`, `error.rs`).
- **Styling system:** Tailwind CSS 4, shadcn/ui (Radix, "Nova" preset),
  Lucide icons, bundled Geist Variable font. Custom design tokens in
  `src/styles/globals.css`: cool-neutral dark theme (default) and light
  theme, restrained blue accent, subtle borders, 0.55rem base radius, thin
  themed scrollbars, page-enter animation, reduced-motion support.
- **Application shell:** compact sidebar (brand, version badge, grouped
  navigation for all nine pages, honest "Local only" status, appearance
  menu) plus sticky page headers and animated routed content area.
- **Navigation:** HashRouter with routes for Overview, Devices,
  Remote Desktop, Displays, Files, Clipboard, System Monitor, Shortcuts,
  Settings and a not-found catch-all. Navigation model lives in
  `src/lib/nav.ts` (single source of truth).
- **Pages:** every page renders a polished, honest state — real host
  information (Overview, Settings), the real local monitor layout
  (Displays, via the Tauri window API), and clearly-labelled empty/planned
  states elsewhere. No invented devices, no fake controls.
- **Rust backend:** modular Tauri command layer with a shared `AppError`
  (`{ kind, message }` serialisation) and the first real command `app_info`
  (name, version, OS, arch, hostname) with unit tests.
- **Theming:** next-themes (class strategy, dark default, light + system),
  persisted locally; controllable from Settings and the sidebar.
- **Quality tooling:** ESLint 10 (flat config, typescript-eslint,
  react-hooks, react-refresh), Prettier, Vitest + Testing Library
  (jsdom), cargo fmt/clippy/test configured.
- **Documentation:** AGENTS.md, README.md, PROGRESS.md, TASKS.md and
  docs/PRODUCT.md, docs/ARCHITECTURE.md, docs/SECURITY.md,
  docs/ROADMAP.md, docs/DECISIONS.md.
- **.gitignore** covering node_modules, dist, coverage, Rust target,
  generated Tauri schemas and environment files.

### Verification (actual results)

- `npm run typecheck` — pass
- `npm run lint` — pass (0 errors; 3 expected react-refresh warnings from
  shadcn variant exports)
- `npm test` — 3 files, 5 tests, all pass
- `cargo check --all-targets` — pass
- `npm run tauri dev` — application window launches (see completion report)

### Known limitations

- No networking yet: the "Local only" status is literal; discovery, pairing
  and device data arrive in the next milestone.
- OS version string is not yet reported (planned with the monitoring
  milestone via `sysinfo`); `app_info` reports the OS family only.
- App icons are still the Tauri template icons.

### Next milestone

Discovery & pairing — mDNS discovery, authenticated pairing, encrypted
transport (see docs/ROADMAP.md M1).

---

## v0.0.1 — Repository initialisation (2026-12-26)

- Git repository initialised; empty working tree.

---

## Task 008 — Device discovery and persistent pairing (2026-12-27)

- Enabled the controller bridge and added a foreground pairing service,
  direct IP entry, approval, revocation and paired desktop selection to the UI.
- Saved role-specific identities and trust across restarts. Trust and pending
  requests use locked, atomic file updates shared by the app and CLI.
- Bound pairing codes to the TLS session using the RFC 9266 exporter.
  Protocol version 2 requires older pairings to be confirmed again.
- Added active-session revocation checks and repaired reconnect behavior
  after a remote shutdown. In-flight dials now follow endpoint changes.
- Windows verification passed the workspace check, Clippy and 126 Rust tests
  with 7 ignored interactive tests. Frontend type checking, lint, formatting,
  12 tests and the production build passed. The Tauri dev window launched and
  responded. Its existing React theme script warning remains.
- Ubuntu verification on zvserver passed controller, identity, pairing and
  transport tests. The isolated Xvfb test verified persistent pairing, video,
  pointer movement, a clipboard round trip and a 500,000-byte file. Test tools
  were extracted into a temporary directory. No system packages or firewall
  rules were changed.
- Physical Windows-to-Linux connectivity, cross-machine mDNS, real GPU
  capture and multi-monitor input handoff remain unverified. Only one
  desktop session is active at a time. Linux viewer input suppression and
  Wayland capture remain unsupported.
- The frontend build reports a 510 kB JavaScript chunk. Physical display
  validation and simultaneous monitor sessions are the recommended next work.

## Media worktree reconciliation (2026-12-27)

- Merged the media worktree history into the primary workspace. Its engines
  had already been integrated and extended in the primary branch.
- Restored the branch's low-bandwidth transfer scheduling fixes and added the
  corresponding regression test. The media worktree remains available.

## Task 009 — System audio streaming (2026-12-27)

- Added opt-in system-output audio to desktop protocol version 2, using WASAPI
  loopback on Windows and PulseAudio utilities on Linux. Headless sharing
  accepts `--audio` when a PulseAudio server is available.
- Added bounded 20 ms PCM packets, Windows device-format conversion, and a
  separate QUIC stream. The QUIC server stream limit now covers audio.
- Windows audio conversion and QUIC exchange are tested automatically.
  Physical audio capture/playback and Linux audio devices remain unverified.

## Task 010 — Concurrent desktop sessions (2026-12-27)

- Added independent foreground views on distinct physical displays and a
  session list with targeted disconnects and file sends.
- Centralized Windows input suppression in one monitor flow. Layout changes
  release remote input and rebuild the hook. Failure or emergency release ends
  control sessions.
- Automated tests cover routing across negative and positive monitor
  coordinates, release ordering, duplicate assignments and cancellation.
  Windows physical multi-monitor handoff and concurrent video remain unverified.

## Task 011 — Interactive display assignment (2026-12-27)

- Added a physical-coordinate display map with selection, assignment status,
  resolution and position. The map follows OS display changes.
- Display selection opens the desktop form with that display preselected.
  Assigned displays cannot be selected for a second session.
- Added layout and navigation tests covering negative origins and assignment.
  Physical handoff remains unverified on this environment.

## Task 012 — Scoped files and clipboard (2026-12-27)

- Added locally configured read-only libraries, a paginated remote browser,
  explicit downloads and revocation. Absolute host paths stay local.
- Added native file drops, transfer progress, and resumable direct transfers
  with verified checkpoints bound to the peer and file hash.
- Added a separate opt-in for copied regular files. Both endpoints must grant
  clipboard and file access. Files are verified before clipboard publication.
- Automated QUIC tests cover scoped browsing, revocation, resume and corrupted
  checkpoints. Native file drops and clipboard files on physical desktops
  remain unverified. Library downloads currently restart after interruption.

## Task 013 — Monitoring and management (2026-12-27)

- Added live local and authorized remote CPU, memory, disk, network and
  available temperature metrics using sysinfo.
- Added host-local per-controller grants for metrics, shell, power and Linux
  Docker/systemd operations. The System Monitor page exposes these controls.
- Added a bounded line-oriented shell, typed power actions and a local
  Wake-on-LAN sender. Linux service names are validated and commands run
  without shell interpolation or privilege elevation.
- Paired loopback tests verify denied and granted metrics, a harmless shell
  command and grant revocation. A local UDP test verifies the magic packet.
  Real power transitions, Linux service actions and hardware sensors remain
  unverified. The shell has no PTY and does not provide full-screen TUI support.
- Ubuntu on zvserver passed the agent check and management integration tests
  using a temporary source tree. No firewall or system settings were changed.

## M6 — Daily use and distribution (2026-12-27)

- Added persisted Windows switching shortcuts, branded icons, lazy page
  loading and a smaller idle input loop. The emergency release chord remains
  fixed. Linux controllers remain view-only.
- Finished multi-display host sharing with distinct ports and one paired
  controller. Added native drag-out for files downloaded from scoped libraries.
- Added bounded foreground reconnection after transport interruptions.
  Input is released before retrying, identities are checked again, and queued
  transfers are discarded. Explicit stops and emergency release do not retry.
- Built an unsigned Windows NSIS installer and Ubuntu desktop and foreground
  agent Debian packages. The agent package installs no service. The desktop
  package declares FFmpeg as a dependency.
- Windows workspace check, Clippy and tests passed with 146 tests passing and
  7 ignored. Frontend formatting, type checking, lint, production build and
  21 Vitest tests passed. The Tauri dev process launched successfully.
- Ubuntu workspace Clippy passed. The agent suite passed 20 tests with 4
  ignored. The paired private-Xvfb test verified video, pointer input,
  clipboard round trip and a 500,000-byte file. A separate private-Xvfb test
  interrupted a host session, reconnected the pinned controller and verified
  clean stop. These tests used software H.264 and loopback networking.
- The Windows installer and both Debian packages were built and their
  metadata inspected. The installer was not installed. macOS remains
  unsupported and its porting requirements are in docs/PLATFORMS.md.
- An extracted Ubuntu desktop smoke test could not start WebKit because the
  server lacks its system-path WebKitNetworkProcess helper. The isolated
  sysroot supplied build libraries without installing system packages.
  Launching the installed Ubuntu GUI remains unverified.
- Physical multi-monitor handoff, GPU latency, audio devices, native drag-out,
  power actions and cross-machine discovery still need hardware validation.
  Windows-to-Ubuntu network validation remains blocked by the server's
  password-required sudo access for the previously approved temporary
  firewall rule. No firewall rules were changed.
- The Windows dev launch reports the existing next-themes React script-tag
  warning. Tauri also warns about the existing `com.relay.app` identifier for
  macOS bundles. The identifier was retained to preserve application data.

## Task 007 — Clipboard and file engine validation (2026-12-27)

- Rechecked the merged clipboard and file engines against the updated Task 007
  specification. The existing engine commits are part of the unified history.
- Fixed Windows HTML fragment round-tripping after a private window-station
  test exposed the extra CF_HTML wrapper. Added native clipboard tests for
  Unicode, rich formats, image alpha, file references, notifications and echoes.
- Replaced Wayland clipboard polling with standard data-control selection
  events. Private headless Sway testing verified repeated image changes with
  identical MIME types. The ext-only path is compiled and remains unverified.
- Added private Xvfb and headless Sway test scripts. The Windows test creates a
  noninteractive window station in a subprocess and never switches desktops.
- Extended the standalone file demo with progress, corruption rejection and
  checkpoint recovery. Windows and Ubuntu both passed a sparse-file read beyond
  4 GiB. Ubuntu local benchmark results are in the file crate's benchmarks
  directory. The measurements do not represent network throughput.
- Physical desktop clipboard and native drag-and-drop still need interactive
  validation. Standalone drag-and-drop requires a host window; the integrated
  application already supports native drag-out for verified downloads.
- Added an opt-in standalone native drag-out example with a temporary synthetic
  file. The Windows example compiles and passes Clippy. Interactive dragging
  remains unverified.

### Task 007 native panel follow-up

- Added endpoint-side approval and identity checks for panel drops and a
  standalone native host with local and simulated remote panels. Transfers use
  the existing scoped, verified receiver. No networking or Tauri UI changed.
- Windows and Linux native examples compiled and passed Clippy. Linux native
  linking and a private Xvfb drag, confirmation and verified copy passed. The
  new drop authorization and cancellation tests passed on Windows and Linux.
- Private virtual KWin 6.7.4 advertised ext data control without wlr. The
  registry assertion and all four native Wayland clipboard tests passed.
- Windows workspace checks, Clippy, tests, frontend build and 21 frontend tests
  passed. Physical desktop clipboard and drag validation remains unverified
  under the isolated-display testing restriction.

### Task 007 Windows shell drop verification

- Tested the Windows shell HDROP query path with synthetic movable memory.
  Unicode paths and the 32-file limit passed. This exercises the native parsing
  code without changing the clipboard or using the physical desktop.
- Updated clipboard and task reports to reflect the verified KWin results.

### Task 007 controller-mediated drop authorization

- Added a validated drop-offer transport message and a receiving-side path for
  transfers forwarded by an authenticated controller. The destination requires
  a local relay permission, a current share grant and explicit approval.
- Windows and Linux tests cover controller-mediated copying, denied permissions,
  rejected approvals, invalid offers, cancellation and revocation. The Windows
  shell test covers HDROP parsing without physical input. A second private
  window-station test verified the native subclass routes a synthetic drop to
  the correct panel and delivers the event.

### Task 007 private Wayland drag validation

- Added a private headless Sway test with a virtual pointer restricted to its
  test runtime. A native GTK drag, confirmation and verified copy passed on
  the isolated Wayland compositor. Xvfb covers the X11 path separately.

### Task 007 filesystem watch error handling

- Preserved native watcher errors when the invalidation queue is full and
  rechecked read grants after waiting. Added tests for errors, changes and
  revocation.
- Windows and Linux file-crate tests and Clippy passed. Linux validation used a
  fresh temporary build directory on the authorized server, which was removed.

### Task 007 receiver paste approval

- Require a local decision before the desktop host requests copied file contents.
  Rejected, unavailable and timed-out confirmations decline the offer. Added
  bounded batch validation, a deferred-paste example and isolated dialog tests.
- Private Windows and Xvfb dialog tests cover the native confirmation paths.
  Physical desktop validation remains outstanding under the test restriction.
- Desktop protocol version 5 rejects older peers without the paste approval
  step. Windows workspace checks and 157 tests passed. Linux agent checks and
  25 tests passed. A separate private Xvfb video reconnect test also passed.

### Task 007 library authorization audit

- Bound persisted library IDs to open share handles and rechecked the local
  configuration on subsequent operations. Removed libraries, changed roots and
  unreadable configurations now deny further reads and transfer chunks.
- Added regression tests for existing handles and transfers. In-flight filesystem
  operations may finish before a revocation is observed.

### Task 007 native panel drop interoperability

- Registered a Windows OLE drop target alongside the shell drop handler.
  The standalone host accepts copies and checks paths before resolving them.
- Private Windows station tests passed with a Shell data object and synthetic
  shell drops. The Ubuntu native example passed Clippy and a private Xvfb drag
  with verified copied contents. Physical desktop gestures remain unverified.

### Task 008 discovery lifecycle and limits

- Stopped mDNS browsing and advertising when the owning service is dropped,
  including on startup errors. Loopback listeners no longer advertise on the
  LAN, and explicitly bound listeners advertise on their own interface.
- Validated advertised fingerprints and endpoints, bounded display claims and
  capped the registry at 256 entries. The controller now removes stale entries.
- Windows and Ubuntu discovery and controller tests and Clippy passed. These
  tests cover local mDNS and loopback pairing. Cross-machine discovery and
  physical input remain unverified.

### Ubuntu packaged desktop launch follow-up

- Added a private Xvfb smoke script for the packaged desktop. It checks the
  window and WebKit web process without using the physical display or home.
- Extracted the existing Debian package and WebKitGTK dependencies into a
  private filesystem. Launch reached WebKit, which failed to start its sandbox
  because nested user namespaces were denied. No system packages or security
  settings were changed. The installed-package launch remains unverified.

### Native multi-file drops

- Queue a native drop as one selection and validate every source before sending
  the first file. The sender enforces the receiver's session byte and file limits.
- Windows workspace checks, Clippy and tests passed, including a loopback QUIC
  transfer of two files and rejection of an invalid selection. Frontend checks,
  23 tests and the production build passed. Physical drag gestures remain untested.

### Task 008 remote system management

- Added cached system telemetry, bounded chart history, available GPU and battery
  counters, process filtering and identity-bound process termination.
- Added authenticated interactive ConPTY and Unix PTY terminals with resizing,
  multiple tabs, bounded queues and ongoing permission checks.
- Added typed power actions, read-only capability queries and cancellable,
  host-local schedules that recheck authorization before execution.
- Windows workspace compilation, Clippy and tests passed. Private Windows
  PowerShell and CMD PTY tests, authenticated terminal revocation, and child
  process identity tests passed. The desktop launched on a private window station.
- Ubuntu agent tests and Clippy passed in an isolated source snapshot. Physical
  GPU counters, real power transitions and two-computer interaction remain
  unverified. No physical input or power controls were exercised.

### Task 009 — Background operation and installation

- Added opt-in login startup, tray controls, incoming notifications, persisted
  pairing-host preferences and bounded recovery. Desktop sharing still requires
  explicit selection after login.
- Added a restricted Windows service host and Linux user and system unit
  definitions. Boot services support locally granted read-only metrics only.
  Added agent packaging scripts and installation instructions without enabling
  services or changing firewall settings.
- Windows workspace compilation, Clippy and tests passed in a private build
  directory. The desktop launched on a private window station. Frontend checks
  and production frontend build passed.
- Ubuntu isolated agent tests and Clippy passed. Systemd unit syntax, loopback
  pairing and graceful service termination were checked without installation.
  Actual login startup, boot, Windows SCM registration, installer upgrades and
  Linux desktop GUI launch remain unverified. No standalone artifacts were built.

### Task 010 — Security and reliability review

- Reviewed trust boundaries and fixed certificate pinning, partial-frame
  cancellation, malformed messages and unauthenticated connection admission.
- Updated the Linux portal and notification dependencies to avoid the affected
  D-Bus graph. Added a public OSV audit script with target graph filtering.
- Added real onboarding, a user guide and troubleshooting. Documented the
  security review and its limits.
- Windows workspace tests, Clippy, frontend checks and a private desktop
  launch passed. Linux agent and instance tests, full desktop compilation and
  Clippy passed in an isolated SDK environment. The concurrent loopback test
  passed with four clients and 2 MiB of bulk traffic per client.
- Physical GPU and display performance, extended leak profiling, live
  installation and power transitions remain unverified. No standalone
  artifacts were built.

### Task 011 — Self-hosted internet connectivity and pairing

- Added direct-first, opt-in self-hosted iroh routes with encrypted inner
  QUIC/TLS, bounded packet forwarding, path statistics and conservative
  RTT-based video bitrate adaptation.
- Added a relay container example and deployment guide. No public relay is
  selected automatically.
- Added host-issued, single-use invitations valid for 24 hours. The controller
  checks the host fingerprint before sending the secret over TLS. The host
  stores its hash and pins the controller certificate after redemption.
- Added optional repeat desktop access for one selected paired controller.
  The host can arm sharing in advance and stop it at any time.
- Windows workspace Clippy and tests passed, including real loopback TLS
  invitation redemption, wrong-host rejection and single-use enforcement.
  Linux agent, pairing and connectivity tests, the invitation test, desktop
  compilation and Clippy passed in an isolated source tree. A private Xvfb
  test verified interrupted and clean-disconnect repeat access. It exposed a
  socket-rebinding issue that was fixed by retaining the listener.
- Independent WAN, NAT traversal, relay deployment and migration tests
  require separate networks and a deployed relay. No standalone artifacts
  were built.

### Signed desktop update channel

- Added periodic GitHub release checks, verified background downloads and
  Settings controls. Installation requires confirmation and is blocked while
  desktop sessions, terminals or hosting are active.
- Added a manually dispatched draft-release workflow and one-time signing
  setup instructions. Development and unconfigured builds make no requests.
  Linux in-app updates require the AppImage distribution.
- Windows Rust Clippy and tests, 33 frontend tests, type checking, lint,
  formatting, frontend build and a private desktop launch passed.
- No production signing key, GitHub repository or release is configured.
  Actual signed installation and the GitHub workflow remain unverified.
  Standalone artifacts were not built.

### Task 012 — Remote audio and remembered connections

- Replaced raw system audio with bounded 20 ms Opus frames over encrypted
  QUIC. Added adaptive buffering, video-clock alignment, quality, output
  selection, volume, mute and receiver delay reporting.
- Added separately authorized controller microphone forwarding and input
  selection. Audio device errors are reported with bounded retry attempts.
- Added locally saved connection settings, one-click reconnect and opt-in
  remembered host access with explicit revocation. Relay access tokens are
  never saved. Remembered access restores only in the interactive user session.
- Windows workspace compilation, Clippy and tests and frontend checks and
  build passed. Linux isolated desktop compilation and Clippy passed, and
  loopback tests exercise Opus over the authenticated transport. A QUIC stream
  limit regression discovered by those tests was corrected.
- Physical capture, playback, device changes, audio quality and end-to-end
  synchronization remain unverified. No standalone artifacts were built.

### Task 013 — Advanced server administration

- Added typed Docker, Compose, systemd, Windows service and scheduled task
  management with separate host read and control permissions. Container
  terminals require shell access as well.
- Added headless permission commands, host-configured shortcuts and Compose
  projects, device groups, dashboards, opt-in history and threshold alerts.
- Preserved existing TLS-bound pairings across the protocol upgrade. Both
  endpoints must run the same wire protocol version.
- Windows read-only service and scheduled task inventory smoke tests passed.
  Frontend checks and production build passed. An isolated desktop launch
  detected the Relay window. Workspace Rust and Linux results are recorded in
  docs/ADMINISTRATION.md.
- Real Docker, Compose, systemd and Windows service or task mutations remain
  unverified. No privileged operations or standalone builds were performed.

### Integration follow-up — server timers and dependency audit

- Added Linux systemd timer inventory and confirmed execution of the single
  service resolved by the host. Inventory parsing and validation are tested.
- Updated the signed updater dependency to resolve ZIP advisories. Windows and
  Linux OSV graph checks report no in-scope vulnerabilities, and npm audit
  reports zero. Bincode and Windows Chrono remain unmaintained dependencies.
- Windows workspace Clippy and tests, frontend checks and production build,
  and isolated Linux desktop and headless checks passed. Live service and timer
  mutations remain unverified.

### Task 015 follow-up — configurable headless Linux displays

- Added bounded, even-sized private X11 resolutions and optional direct
  application launch with explicit arguments. The default remains xterm at
  1280 × 720. The application runs as the agent account.
- Linux unit tests and strict Clippy passed. An isolated 1600 × 900 Xvfb
  end-to-end test verified pairing, video, pointer input, clipboard round trip
  and file transfer. No physical input or privileged operations were used.

### Task 015 follow-up — persistent display identities and localization

- Saved connections resolve monitor identities against the current inventory.
  Missing, ambiguous and legacy runtime IDs require a new selection. Windows
  monitor paths can change with ports or drivers. X11 output names identify
  connectors.
- Localized the Remote Desktop controls and video options in Polish. Frontend
  checks and the production build passed. Windows physical monitor identity
  behavior remains unverified.

### Task 015 follow-up — keyboard mappings and shared-folder reliability

- Added optional controller-side letter-position mappings for QWERTY, QWERTZ
  and AZERTY. Physical keys remain the default. Symbols and numbers follow the
  host layout. Tests cover reversible mappings and key release and repeat.
- Synchronized shared-folder configuration readers with atomic updates. This
  addresses a Windows access-denied race observed in a loopback test. Added a
  concurrent read and update regression test.

### Task 014 — Mobile controller integration

- Scoped native input, clipboard, file and media operations to a session ID.
  Backgrounding cancels pending connections and terminal starts. Fixed secondary
  pointer release and cleanup of canceled or queued mobile uploads.
- Android Rust, JNI and Java compilation passed for arm64-v8a and x86_64 on
  integrated commit `1091e47` using SDK 35, NDK 26.1, JDK 17 and Gradle 8.9.
  The following Rust change addressed Clippy conditionals only. No APK was
  packaged or installed. iOS compilation and physical-device behavior remain
  unverified without macOS, Xcode and devices.

### Task 015 — Streaming and display reliability

- Reused the X11 BGRA capture buffer and retained only the newest decoded
  presentation frame. Compressed packets stay ordered and bounded.
- Display changes release input and reconnect only to the same resolved monitor
  identity through the authenticated handshake. Emergency stop takes precedence.
  Remembered share revocation uses the stable identity after runtime IDs change.
- A private 60.43-second Linux Xvfb loopback soak on `6681b53` received 1,303
  frames and decoded 1,301 without a six-second stall. Five-second samples of
  the test process and live descendants peaked at 246.2 MiB summed RSS and
  recorded 78.9 CPU seconds. The private painter, Xvfb and sampler were excluded.
  Shared pages may be counted twice, and sampling can miss transient peaks.
- A four-second synthetic software H.264 demo reached 60.12 encoded fps at a
  60 fps target and 71.89 fps at a 120 fps target. Physical GPU, 4K, monitor,
  gamepad and long-duration performance remain unverified.

### Task 016 — Integration and polish

- Expanded Polish interface coverage and tests. Preserved local settings,
  diagnostics, signed-update verification and release documentation.
- Fixed startup restoration and stop/revocation races, persistent internet
  routing keys and abandoned transfer cleanup. Saved routing tickets from
  earlier ephemeral hosts require one replacement.
- Windows private Tauri launch detected the Relay window without physical
  input. Android native compilation and isolated Linux headless checks passed.
  Real WAN, physical audio and power, service installation, signing and release
  artifacts remain unverified or deferred. No standalone installers were built.

### Integrated verification — 2026-12-28

- Windows workspace formatting, all-targets checking and strict Clippy passed.
  The workspace test run passed 261 tests with 18 ignored and no failures.
- Frontend type checking, ESLint, Prettier, 67 Vitest tests and the production
  build passed. Vite reports a chunk above 500 kB. The jsdom canvas warning
  remains in the test output.
- The private Windows Tauri launch detected the Relay window and closed its
  isolated job. No physical input was sent.
- Isolated Linux desktop checks and private Xvfb end-to-end testing passed.
  The separate 60-second soak and its sampling limits are in
  [Task 015](docs/milestones/015-streaming.md).
- Android native Rust, JNI and Java compilation passed for arm64-v8a and
  x86_64 on `1091e47`. The later `1fb0b50` change only adjusts Rust cleanup
  syntax. iOS builds require macOS and Xcode.
- The checklist contains 188 checked items out of 228. Open items include
  physical power and audio transitions, hardware streaming and monitor tests,
  independent WAN and relay deployment, login and boot testing, and signed
  release artifacts. Installation and standalone builds were deferred.

### Additional synthetic GPU validation

- Relay's Windows H.264 encoder probe initialized NVENC, AMF and Media
  Foundation. QSV failed to initialize. Synthetic H.264, HEVC and AV1 NVENC
  round trips passed through the Relay pipeline with software decoding.
- Six opt-in advanced codec tests passed, including software and automatic
  decoder checks. Physical capture and sustained GPU performance remain open.
- After adding the opt-in GPU tests, final workspace formatting, checking,
  strict Clippy and tests passed with 261 passed and 21 ignored. The seven
  synthetic codec tests were run separately and passed.

### Private Linux display recovery validation

- Added an opt-in Xvfb test that changes the virtual resolution and restores
  it while two authenticated desktop sessions reconnect and resume video.
  Five runs passed at 1280 × 720 and 960 × 540. Input and other sharing
  capabilities were disabled. Linux agent Clippy passed with warnings denied.
- The test checks the X socket's process identity before resizing. Physical
  monitor disconnects and Windows display changes remain unverified.

### Task 008 — Authorization and GPU monitoring follow-up

- Management requests, running terminals and scheduled power operations now
  recheck the authenticated certificate. Scheduled operations also check
  shutdown before execution. Fake-executor tests cover completion, failure,
  cancellation and revocation without changing the machine's power state.
- Windows NVML returned live RTX 4070 utilization, temperature, VRAM and power
  readings. Linux detected an Intel GPU without those sensor counters. NVML
  initialization is retried after 30 seconds if unavailable at startup.
- Focused Windows and Linux scheduler and monitoring tests passed. Windows
  strict Clippy passed. Real power transitions remain unverified.

### Task 011 — Self-hosted HTTPS relay validation

- Fixed the example relay configuration to require an access token. The
  upstream default otherwise allows all clients.
- A private HTTPS relay test passed certificate and token rejection, relay-only
  routing, persisted host restart and pinned inner QUIC exchange. A separate
  upstream CLI test confirmed the example rejects missing and empty tokens.
- The connectivity suite passed 9 tests with one opt-in CLI test. The CLI
  test passed separately. Docker, independent networks and NAT remain open.

### Task 015 — X11 capture performance

- Retain pristine X11 images only during cursor-only intervals. A private
  Xvfb regression checks cursor movement and screen damage for ghost pixels.
- Three paired short runs improved median 1080p60 capture and software codec
  throughput from 50.83 to 55.74 fps. The 4K60 result was 14.79 to 15.73 fps.
  Measurements exclude network and presentation. GPU device access was
  unavailable on the Linux test host. See [streaming validation](docs/milestones/015-streaming.md).
- Linux media tests and strict Clippy passed. The software decoder regression
  now permits intentional eviction of stale frames while checking order,
  timestamp mapping and delivery of the final frame.

### Device ID pairing and remembered access

- Added pairing by the host's persistent device ID, using discovery or an
  explicit reachable address. The host identity is checked before pairing.
- The existing comparison flow still requires approval on both computers.
  Invitations remain available for pairing without simultaneous approval.
- Clarified that invitations expire after 24 hours while saved trust and
  explicitly remembered access remain until revoked. Access is stored locally.
- Added a loopback test covering mismatched IDs, pairing, restart and
  reconnection without another approval, plus a frontend form test.
- Windows controller integration tests passed (7), along with strict controller
  Clippy, desktop Rust checks and tests (30 passed, 1 interactive test ignored).
  Frontend checks passed (68 tests), the production build succeeded and the
  development window launched with isolated test data.

### One-click desktop access and bundled runtime

- Added short Relay IDs for lookup, explicit persistent unattended grants, an
  authenticated per-controller screen catalog, one-click connections and screen
  selection. Windows can cycle shared screens with Ctrl+Alt+Page Up/Down.
- Corrected Windows pointer anchoring during remote routing. The emergency
  release remains Ctrl+Alt+Shift+F12. Physical keyboard, mouse and monitor
  handoff still need validation on two computers.
- Desktop builds prepare checksum-pinned FFmpeg with an OpenH264 fallback and
  include license information. Windows installers use the offline WebView2
  installer. The release draft also receives pinned media source archives and
  build recipes. Review all linked dependency notices before publication.
- Windows workspace checks, strict Clippy and tests passed. A synthetic
  OpenH264 encode/decode and reconfiguration round trip passed. Authenticated
  catalog loopback tests covered paired, unpaired and restricted peers.
- A separate development window launched with isolated data. A local NSIS
  debug build was inspected for bundled FFmpeg and signed using a disposable
  test key. The production signing key remains in GitHub Actions.
- Linux packaging and physical two-machine input are unverified for this
  change. Linux controllers remain view-only. Direct connections require
  reachable UDP ports. Short IDs require discovery or an address.
- Linux headless testing exposed an FFmpeg abort on missing GPU libraries.
  Automatic decoding now selects software without an accessible render node
  and can replay a bounded GOP after a hardware failure. A synthetic forced
  failure test verified ordered output without duplicate presentation.
- The Linux agent check and authenticated catalog tests passed on zvserver.
  The private Xvfb end-to-end test verified pairing, video presentation,
  pointer movement, clipboard round trip and a file transfer. The Windows
  NSIS debug bundle included FFmpeg and offline WebView2. Physical Windows
  keyboard capture and monitor handoff still require a two-PC test.
- The Windows workspace suite passed with loopback networking enabled and a
  workspace-local temporary directory. Strict Clippy and frontend checks passed.

### Returning to a trusted computer

- Moved the computer list above pairing forms and saved sessions. Setup
  collapses for returning users and remains available through Add a computer.
- Added inline connection failures and retry actions. Verified retry targets
  the same computer in the Polish accessibility suite. All 71 frontend tests,
  both updater tests and the production frontend build passed.

### Overview quick connect

- Added direct connections to trusted PCs from Overview and refresh session
  status immediately after connecting. Reuse empty session lists on idle polls.
- Shared the device subscription between Remote Desktop and its setup form.
  A regression test verifies one device fetch when navigating from Overview.
- Windows development launch, frontend build and 72 frontend tests passed.
  Physical two-PC latency and frame rate were not measured.

### 0.2.0 performance preview

- Added immediate packet submission and codec output wakeups while keeping
  bounded queues and the existing window responsiveness checks.
- Added per-session FPS, grouped permissions and moved session actions up.
- Bundled OpenH264 notification and reconfiguration tests and a synthetic
  NVIDIA NVENC round trip passed on Windows. The Rust workspace suite and
  strict Clippy passed. Two-PC latency and physical input remain unverified.

### Windowed viewing and shorter IDs

- Added remembered viewer mode, foreground-only Windows window input and
  fitted pointer mapping. Full monitor keeps its existing routing path.
- Added nine-digit lookup IDs with legacy support and ambiguity rejection,
  dashboard cards and directional display selection.
- A native Windows test presented synthetic frames before and after a resize.
  Focus loss, emergency release and letterbox tests passed. Live keyboard
  and mouse operation between physical computers remains unverified.

## One-time desktop approval and interactive latency

- Added optional pair-and-share and confirm-and-connect actions. A local
  completion event ties the host grant to the exact mutually confirmed
  request after trust is recorded. Pair-only and denial remain available.
- Windows viewer control defaults on for trusted peers and remembers a
  view-only choice. Switching screens retains the current control setting.
- Removed the second live capture limiter, added two flush ticks after
  changes, and disabled output frame threading for FFmpeg BGRA output.
- On this Windows machine a five-second synthetic 1080p60 H.264 NVENC run
  with automatic decoding averaged 58.075 ms to decode before and 24.513 ms
  after the output threading change. Encoded throughput was 57.99 and 57.88
  FPS respectively. This bypasses live capture, transport and presentation.
- Verified loopback pairing completion and reconnect plus synthetic NVENC
  and OpenH264 round trips. Two-PC input latency and live FPS remain unverified.
- Passed 274 workspace tests, 74 UI tests, two release checks, strict Clippy,
  formatting, frontend build and synthetic H.264, HEVC and AV1 over QUIC
  using development FFmpeg. The isolated Windows debug window responded.
  React logged a client-rendered script warning during launch.

## Automatic discovery and device grid

- Overview shows nearby and saved computers, remote viewing mode, local
  ID and pairing status. Select a computer to pair or reconnect. The shared
  approval panel remains available across desktop routes.
- Opening Relay starts the pairing listener without enabling login startup,
  installing a service or changing firewall rules. A saved binding takes
  precedence over the default. Explicitly stopping pairing persists across
  restarts. Existing desktop grants are managed separately.
- Tested the Windows debug app with isolated data and confirmed the app
  bound its saved loopback UDP address without a start action. Workspace
  tests passed (275), along with 76 UI tests and two release checks. The
  LAN flow between separate physical machines remains unverified.

## Interactive performance and timing

- Windowed and monitor input wake the sender on events. The native flow
  worker waits for notices instead of sleeping between batches. Windows
  requests a 1 ms timer period during active sessions only.
- Automatic direct streaming follows the source refresh up to 144 FPS at
  up to 1080p. Capture cadence adapts to the available bitrate. The viewer
  displays measured local stage timings. Hardware H.264 is preferred for
  automatic direct connections and its decoder gets explicit frame boundaries.
- Reduced Windows capture buffer initialization and used direct D3D11
  back-buffer uploads when no conversion, layers or scaling are needed.
- The Windows resize test passed with both scaled and exact-size frames.
  Run the ignored relay-agent desktop test `synthetic_interactive_latency`
  with NVENC and the bundled FFmpeg for a moving synthetic window, pinned
  QUIC loopback and D3D11 presentation. In two 960×540 runs targeting 120 FPS
  with a one-second warmup, the three-second sample delivered 238 frames
  before the timer request and 359 after. Median latency dropped from 19.43
  to 12.88 ms and p95 from 22.15 to 15.36 ms. These are individual local
  measurements from raw submission to presentation submission. Physical
  input, real capture, LAN conditions and monitor scanout remain unmeasured.
- Standalone 1080p120 synthetic NVENC demo, 6 s at 12 Mbps with auto
  decoding, before and after the decoder changes. Mean decode time fell
  from 17.024 to 9.297 ms, encoded rate was 115.22 then 115.41 FPS, and
  the consumer retrieved 561 then 580 decoded frames. An overlapping
  workspace run recorded 103.43 encoded FPS and 13.169 ms decode.
- Passed 278 Rust workspace tests, 76 frontend tests, two release checks,
  strict Clippy, formatting, frontend production build and Windows debug
  launch. Explicit synthetic NVENC, OpenH264 and H.264/HEVC/AV1 over QUIC
  tests passed. The existing React script warning and bundle size warning
  remain. No physical two-PC session or Linux desktop was tested here.

## Desktop redesign and H.264 latency

- Reworked ten desktop destinations. Overview accepts a Relay ID or IP and
  shows computer tiles. Trusted direct peers use quick connect. First-time
  pairing retains explicit code comparison. Tools, advanced permissions
  and diagnostics open on demand. Reduced unchanged host poll redraws.
- Changed local H.264 encoder framing and Windows presentation scheduling.
  At 1080p60, synthetic NVENC submission to packet averaged 24.070 ms
  before and 7.187 ms after over six seconds at 12 Mbps. Encoded throughput
  changed from 57.91 to 58.51 FPS.
- Three 960×540 encrypted loopback runs after compilation each presented
  360 frames in three measured seconds. Median raw-to-submit was 3.99–4.08 ms
  and p95 was 7.02–7.29 ms. During concurrent builds a run delivered only
  58 frames with p95 120.68 ms. The harness uses blocking presentation.
  It excludes capture, physical network, input and scanout. The separate
  native resize test exercised nonblocking presentation.
- Passed 280 Rust workspace tests (27 ignored by default), strict Clippy,
  four explicit media tests, native window and synthetic loopback tests,
  82 frontend tests, two release checks, formatting, lint, type checking,
  frontend build and a Windows debug launch. Checked Overview, Devices
  and Remote Desktop at 800 and 1100 px with simulated IPC. The React
  script and bundle size warnings remain. Linux and physical two-PC
  performance still need validation.

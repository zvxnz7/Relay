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
- [ ] Support simultaneous sessions on multiple monitors. The current
      controller supports one session at a time.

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

## M1 — Discovery & pairing (ready)

- [ ] Review the disabled prototype before enabling it. Propagate trust-store
      failures on Forget in all controller states and test persistence after
      restart. Verify event permissions and status labels before UI integration.

- [ ] Investigate and select mDNS implementation for Windows/Ubuntu/macOS
      (candidate: `mdns-sd`); validate on Windows 11 + Ubuntu 24.04.
- [ ] Define the device identity + pairing protocol (out-of-band
      confirmation, per-device keys) and write it into docs/SECURITY.md.
- [ ] Select QUIC/TLS stack (candidate: `quinn` with rustls) and stand up
      an encrypted, authenticated control channel between controller and
      one target device.
- [ ] Persist devices/pairings in SQLite (choose `rusqlite` vs
      `tauri-plugin-sql`; decide in docs/DECISIONS.md).
- [ ] Devices page: real discovered/paired device list, pairing flow UI,
      replace the disabled "Scan network" action.
- [ ] Firewall: request approval before any firewall rule changes.

## M2 — Remote desktop streaming

- [ ] Validate screen-capture path on Windows (candidate: Windows Graphics
      Capture via `windows-capture`/`windows` crate) and measure latency.
- [ ] Select hardware encoder path (Media Foundation H.264/HEVC/AV1) and
      transport (WebRTC via `str0m` or `webrtc-rs`, vs raw QUIC datagrams);
      record in docs/DECISIONS.md.
- [ ] Remote Desktop page: session list + live session view.
- [ ] Remote input: keyboard/mouse injection (Windows first), emergency
      local-input restore shortcut.
      Standalone engine and automated tests are in `crates/relay-input`.
      Live Windows suppression and injection validation and application
      integration remain open.
- [ ] Audio streaming (remote audio to controller).

## M3 — Monitors & input flow

- [ ] Displays page: interactive physical monitor arrangement.
- [ ] Assign remote desktops to individual physical monitors.
- [ ] Seamless input redirection when the pointer crosses between local and
      remote monitors (Logitech Flow behaviour).
      The standalone routing engine is implemented. Fullscreen rendering,
      authenticated delivery and interactive validation remain open.

## M4 — Files & clipboard

The local engines are in the shared workspace. Authenticated delivery,
consent controls and session UI are still pending.

- [ ] Remote file explorer (browse paired device filesystems).
- [ ] Drag-and-drop transfers with progress + resume.
- [ ] Shared file libraries.
- [ ] Shared clipboard for text, images and files.

## M5 — Monitoring, terminal & power

- [ ] System metrics: CPU, RAM, disk, temperature, network (candidate:
      `sysinfo`); System Monitor page live data.
- [ ] Remote terminal access (shell over the control channel).
- [ ] Remote shutdown, restart, sleep; Wake-on-LAN.
- [ ] Linux: Docker and systemd service management.

## M6 — Shortcuts, polish & packaging

- [ ] Configurable global shortcuts page (real registration).
- [ ] App icons + branding pass.
- [ ] Windows installer/bundle polish; later: Ubuntu packaging, macOS
      targets.
- [ ] Performance and memory pass; crash/error review.

## Cross-cutting / backlog ideas (not scheduled)

- [ ] OS keyring integration for pairing secrets.
- [ ] Multi-monitor remote desktop (span) experiments.
- [ ] Internationalisation.
- [ ] Telemetry-free update mechanism (local-first constraint).

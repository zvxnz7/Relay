# Relay remaining milestones

The original checklist was empty. This ordered checklist follows the existing
requirements in TASKS.md and docs/ROADMAP.md. Verification on physical hardware
is tracked separately from automated and virtual-display tests.

## M2 — Streaming

- [x] Foreground encrypted H.264 desktop sessions and native viewer.
- [x] Remote system audio with explicit permission and bounded buffering.
- [x] Concurrent desktop sessions.
- [ ] Measure latency and verify GPU capture and input on physical Windows displays.
- [ ] Verify a physical Windows-to-Linux session and cross-machine discovery.

## M3 — Displays and input

- [x] Interactive physical display layout with per-monitor session assignment.
- [x] One input router for simultaneous sessions and emergency recovery.
- [x] Share several host displays on distinct ports with the same controller.
- [ ] Verify pointer crossing on physical multi-monitor hardware.

## M4 — Files and clipboard

- [x] Authorized single-file exchange and text/image clipboard synchronization.
- [x] Scoped remote file browsing and shared libraries.
- [x] Drag-and-drop, progress and resumable transfers.
- [x] Native drag-out of explicitly downloaded library files.
- [x] Opt-in clipboard file synchronization.
- [ ] Verify native drag-and-drop and clipboard files on physical Windows and Linux desktops.

## M5 — Monitoring and management

- [x] Local and authorized remote system metrics.
- [x] Explicitly authorized remote terminal.
- [x] Authorized power actions and Wake-on-LAN.
- [x] Authorized Linux Docker and systemd management.
- [ ] Verify temperature sensors, power actions and Linux service integration on suitable hosts.

## M6 — Daily use and distribution

- [x] Register and persist configurable Windows global shortcuts.
- [x] Replace template icons and finish branding.
- [x] Build Windows NSIS and Ubuntu desktop and agent packages.
- [x] Review resource lifetime and errors, and add bounded session recovery.
- [x] Evaluate macOS target support and record validation requirements.
- [ ] Validate recovery and shortcuts on physical networks and displays.
- [ ] Launch the installed Ubuntu desktop on a host with WebKitGTK installed.

## Validation boundaries

Run automated checks and record actual results at each milestone. Physical
display, GPU, audio and network tests require suitable hardware and permission.
Relay must never change firewall rules without explicit approval.

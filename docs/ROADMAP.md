# ROADMAP.md — Relay delivery plan

Milestones are sequential; each one leaves the application in a shippable,
honest state. Estimates are deliberately coarse — they exist for ordering,
not budgeting.

Task 006 added direct foreground sessions ahead of the remaining discovery,
persistent pairing and multi-session work. See TASKS.md and PROGRESS.md for
the implemented scope and verification gaps.

---

## M0 — Foundation ✅ (complete, v0.1.0)

Application shell, navigation, design system, theming, documentation,
quality tooling, first real backend command. See PROGRESS.md.

## M1 — Discovery & pairing

**Goal:** Relay finds devices on the LAN and pairs with them securely.

- mDNS discovery (validate `mdns-sd` on Windows 11 + Ubuntu)
- Pairing protocol + confirmation UI (out-of-band)
- QUIC/TLS encrypted control channel (validate `quinn`/rustls)
- SQLite persistence for devices and pairings
- Devices page becomes real: discovered list, pairing flow, status

**Acceptance:** two machines (Windows + Ubuntu) discover each other, pair
with confirmation, and exchange an authenticated heartbeat over TLS.

**Dependencies:** none. **Risk:** mDNS behaviour varies by OS/firewall —
validate before committing to a crate.

## M2 — Remote desktop streaming

**Goal:** see and control a paired Windows machine with low latency.

- Screen capture (Windows Graphics Capture) + hardware H.264 encode
- Transport decision: QUIC datagrams vs WebRTC (`str0m`/`webrtc-rs`)
- Decoder + renderer in the controller webview (WebCodecs or platform
  video element — validate)
- Remote keyboard/mouse injection (uInput/SendInput)
- Remote audio streaming
- Emergency local-input restore shortcut

**Acceptance:** interactive session at ≥30 fps with sub-50 ms perceived
latency on the target LAN; emergency shortcut works from any state.

**Dependencies:** M1. **Risk:** encoder/decoder capability matrix across
GPUs; validate early with a spike.

## M3 — Monitors & input flow

**Goal:** multi-monitor workflow with seamless input handoff.

- Interactive physical monitor arrangement (Displays page)
- Remote desktop → monitor assignment
- Pointer-crossing input redirection between local and remote monitors
- Per-monitor session lifecycle

**Acceptance:** moving the pointer across the physical boundary hands
control between local desktop and remote session without clicks or
settings changes.

**Dependencies:** M2.

## M4 — Files & clipboard

**Goal:** move data between machines as easily as between local folders.

- Remote file explorer
- Drag-and-drop transfers with progress and resume
- Shared file libraries
- Shared clipboard (text, images, files)

**Acceptance:** drag a file from a remote explorer pane into a local
window; copy text on one machine, paste on another.

**Dependencies:** M1 (control channel); independent of M2/M3.

## M5 — Monitoring, terminal & power

**Goal:** operate the fleet from Relay.

- CPU/RAM/disk/temperature/network metrics (local + remote) — `sysinfo`
- Remote terminal (shell over the control channel)
- Shutdown, restart, sleep; Wake-on-LAN
- Linux: Docker + systemd service management

**Acceptance:** sleep a remote machine from the Devices page and wake it
with one click; watch live metrics for two devices.

**Dependencies:** M1. **Note:** firewall/WOL broadcast behaviour needs
user approval where required.

## M6 — Shortcuts, polish & packaging

**Goal:** daily-driver quality.

- Configurable global shortcuts (real registration)
- Final icons/branding
- Windows installer polish; Ubuntu packaging; macOS targets
- Performance, memory and error-handling review

**Acceptance:** installed build launches at login (optional), survives
network churn, and all settings persist.

**Dependencies:** all previous.

---

## Sequencing notes

- M1 is the critical path; everything device-facing depends on it.
- M2 and M4 can partially overlap once M1 lands (different teams/branches),
  but this is a single-developer project — execute sequentially.
- Validation spikes (capture, encoder, mDNS) are scheduled **before**
  committing to libraries, per the "validate platform compatibility" rule.

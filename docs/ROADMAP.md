# ROADMAP.md — Relay delivery plan

Milestones are sequential; each one leaves the application in a shippable,
honest state. Estimates are deliberately coarse — they exist for ordering,
not budgeting.

Tasks 006 and 008 added foreground sessions and persistent pairing. Tasks
014–016 added mobile controllers, advanced streaming and release polish.
See TASKS.md, PROGRESS.md and REMAINING_TASKS.md for verification gaps.

---

## M0 — Foundation ✅ (complete, v0.1.0)

Application shell, navigation, design system, theming, documentation,
quality tooling, first real backend command. See PROGRESS.md.

## M1 — Discovery & pairing

**Goal:** Relay finds devices on the LAN and pairs with them securely.

Task 008 integrated mDNS, direct IP entry, QUIC/TLS, code confirmation and
persistent trust into the Devices page and foreground desktop sessions.
The current trust store uses locked JSON files. SQLite remains a future
storage decision.

**Validation:** automated loopback tests cover pairing and reconnects.
Cross-machine mDNS and interactive Windows-to-Linux sessions still need
validation on the target network.

**Dependencies:** none. **Risk:** mDNS behavior varies by OS and firewall.

---

## M2 — Remote desktop streaming

**Goal:** see and control a paired machine with low latency.

Foreground sessions use QUIC streams and a native viewer. H.264 is the
baseline, with optional negotiated HEVC and AV1. The host probes available
encoders. Windows input routing includes an emergency release shortcut.

**Remaining validation:** measure latency and hardware encoding with physical
Windows capture, and verify interactive input across displays. Remote audio
and simultaneous sessions are implemented.

**Dependencies:** M1.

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

**Acceptance:** download a file from the remote explorer and drag the
downloaded file into a local window. Copy text on one machine, paste on
another. Native desktop drag behavior still needs physical validation.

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
- Windows installer and Ubuntu packaging
- Performance, memory and error-handling review

**Acceptance:** installed builds package successfully, settings persist and
interrupted sessions recover with bounded retries. The current roadmap covers
optional automatic startup. Desktop support is limited to Windows and Linux.

**Dependencies:** all previous.

---

## Sequencing notes

- M1 is the critical path; everything device-facing depends on it.
- M2 and M4 can partially overlap once M1 lands. Verify the integrated
  transport and session behavior before release.
- Validation spikes (capture, encoder, mDNS) are scheduled **before**
  committing to libraries, per the "validate platform compatibility" rule.

# ARCHITECTURE.md — Relay system design

## Implemented desktop sessions

The Tauri session commands own a `relay_agent::desktop::Desktop` manager.
It starts a foreground worker with the persistent identity for the selected
controller or host role. The worker checks the peer against that role's trust
store before starting. The worker uses one QUIC connection with separate control,
video, clipboard and file streams. Both endpoints must enable optional access.
Native capture, H.264 encoding and decoding, rendering and input adapters live
in their respective workspace crates. The controller renders a borderless
window on the selected monitor and Windows input routing follows the pointer.
The emergency chord or disconnect stops the session and releases input.

The Linux agent can share an existing X11 display or start a private Xvfb
terminal through `relay-agent headless`. Its display is not a security sandbox.
Linux viewer-side input suppression and Wayland capture are unavailable.
The controller can open one view per physical display, up to 16 views. A single
input flow owns the native hook and routes events to the assigned sessions.
Changing the layout releases remote input before the hook is rebuilt.
Sharing a local display remains exclusive with viewing sessions. File exchange
currently transfers single files to the Relay Inbox, and clipboard sync supports
text and images.

Desktop protocol version 2 adds an independently authorized audio stream.
Windows uses WASAPI loopback and the default output device through CPAL.
Linux uses the default PulseAudio or PipeWire Pulse sink monitor through
`pactl`, `parec` and `paplay`. Audio is 48 kHz stereo signed PCM in
20 ms packets, with bounded device queues. Both users must enable audio.
An unavailable audio device or missing Linux utilities ends the opted-in
session with an error.

## Discovery and pairing

The Tauri application starts a controller runtime that browses for
_relay._udp.local. services. The host starts its agent runtime explicitly
from Devices. The Linux share and headless commands start the same runtime
while sharing. The pairing endpoint defaults to UDP 51820 and the desktop
endpoint defaults to UDP 51821. Direct IP entry works when mDNS is unavailable,
including over a reachable VPN.

Discovery records are untrusted hints. A pairing connection checks the
advertised identity against the TLS peer, then both users compare a short code
derived from the full identities and the TLS exporter channel binding. The
agent stores trust only after local approval and controller confirmation.
The controller pins the
agent certificate. The two role-specific identity and trust directories persist
across restarts. Explicitly entered addresses take precedence over discovery.

Desktop sessions independently check saved trust at both endpoints and pin
the expected public keys during TLS. A periodic trust check ends active
sessions after revocation. Session permissions remain separately granted by
each user. The control endpoint handles discovery, pairing and heartbeats;
desktop traffic uses a separate foreground endpoint.

## Stack

| Concern       | Choice                                 | Notes                                                      |
| ------------- | -------------------------------------- | ---------------------------------------------------------- |
| Desktop shell | Tauri 2                                | Rust backend + system webview; small binaries, no Electron |
| Backend       | Rust, Tokio                            | Session workers and direct network transport               |
| Frontend      | React 19 + TypeScript + Vite 8         | Strict TS, `@/` alias                                      |
| Styling       | Tailwind CSS 4 + shadcn/ui + Lucide    | Tokens in `src/styles/globals.css`                         |
| Theming       | next-themes                            | class strategy; dark default, light + system               |
| State         | Zustand                                | Reserved for device/session state (M1+)                    |
| Routing       | react-router-dom (HashRouter)          | Robust inside the Tauri webview                            |
| Persistence   | Role-specific JSON files               | Atomic replacement and cross-process locks                 |
| Tests         | Vitest + Testing Library; `cargo test` | jsdom for UI; unit tests for commands                      |
| Quality       | ESLint + Prettier; rustfmt + clippy    | See AGENTS.md                                              |

## Repository layout

```
src/
  main.tsx                 entry (StrictMode, global styles)
  App.tsx                  providers + HashRouter + route table
  components/
    layout/                app-shell, sidebar, page-header
    ui/                    shadcn primitives (generated, vendored)
    brand.tsx              logo mark
    empty-state.tsx        reusable empty state
    detail-row.tsx         label/value rows
    theme-menu.tsx         sidebar appearance dropdown
    theme-picker.tsx       settings segmented theme control
  pages/                   one file per navigation page
  lib/
    nav.ts                 navigation model (single source of truth)
    tauri.ts               typed IPC helpers + AppInfo contract
    theme.ts               theme options
    format.ts              display formatting helpers
  hooks/                   use-app-info, use-monitors (loading/ready/error)
  styles/globals.css       all design tokens + base styles
  __tests__/               Vitest + Testing Library suites
  test/setup.ts            jest-dom matchers

src-tauri/
  src/main.rs              binary entry → relay_lib::run()
  src/lib.rs               builder + command registration
  src/commands/app.rs      `app_info` command + tests
  src/error.rs             AppError ({ kind, message } wire shape)
  capabilities/default.json least-privilege window permissions
  tauri.conf.json          window, CSP, bundle config
```

## Frontend architecture

- **App shell** (`AppShell`) renders the sidebar once; the routed page area
  is re-keyed per route so page transitions replay subtly.
- **Navigation** is data-driven from `src/lib/nav.ts`; the sidebar, tests and
  future deep links all derive from it.
- **Data access** goes through `src/lib/tauri.ts` (typed wrappers around
  Tauri `invoke` and window APIs) and is consumed by hooks that expose
  explicit `loading | ready | error` states. Pages render each state;
  nothing is silently swallowed.
- **Design tokens** are the only source of colour/radius/typography. Themes
  swap token values under `.dark`; components never hard-code colours.
- **Testing strategy:** integration tests through `App` (navigation, real
  data via mocked IPC) plus component tests for shared pieces. Tauri APIs
  are mocked at the module boundary (`@tauri-apps/api/core`,
  `@tauri-apps/api/window`).

## Backend architecture

- Commands are grouped by domain under `src-tauri/src/commands/` and
  registered in `lib.rs`. Every command returns `Result<T, AppError>`;
  `AppError` serialises to `{ kind, message }` so the frontend can always
  explain failures.
- Platform-specific behaviour will live behind `cfg`-gated modules with a
  common trait (e.g. `power::PlatformPower`, `input::PlatformInput`), with
  shared orchestration above them.
- The first real command is `app_info` (application identity + host
  hostname/OS/arch). It exists to prove the full IPC path: Rust → Tauri →
  typed frontend hook → rendered UI, including loading and error states.

## Planned runtime architecture

```
┌──────────────────────────── controller PC (Windows) ───────────────────────────┐
│  Relay UI (React)                                                              │
│     │ Tauri IPC                                                                │
│  Relay core (Rust/Tokio)                                                      │
│   ├─ discovery   mDNS browser/registration (candidate: mdns-sd)               │
│   ├─ pairing     authenticated pairing state machine, per-device keys         │
│   ├─ transport   QUIC + TLS 1.3 (candidate: quinn/rustls), one connection    │
│   │              per device: control channel + stream datagrams              │
│   ├─ streaming   screen capture → hardware encoder → decoder → renderer       │
│   │              (candidates: Windows Graphics Capture + Media Foundation;    │
│   │               WebRTC via str0m/webrtc-rs vs raw QUIC — decide in M2)     │
│   ├─ input       keyboard/mouse injection (Windows: uInput/SendInput)         │
│   ├─ power       shutdown/restart/sleep, Wake-on-LAN                          │
│   └─ store       SQLite: devices, pairings, settings                          │
└───────────────────────────────────────────────────────────────────────────────┘
            │ LAN (encrypted, authenticated)
┌───────────┴────────────┐   ┌──────────────────┐   ┌─────────────────┐
│ target: Windows PC     │   │ target: Ubuntu    │   │ target: macOS    │
│ Relay agent (same      │   │ server agent      │   │ (later)          │
│ core, agent mode)      │   │ + systemd/docker  │   │                 │
└────────────────────────┘   └──────────────────┘   └─────────────────┘
```

### Discovery

- mDNS/DNS-SD for zero-configuration device detection on the LAN.
- The implementation uses `mdns-sd`. IP entry remains available when browsing
  or advertising fails.
- Each device advertises a service type (e.g. `_relay._udp.local`) carrying
  a stable device ID; the controller browses for it.
- Validation task: confirm behaviour on Windows 11 (including firewall
  prompt behaviour), Ubuntu 24.04 (avahi) and later macOS.

### Pairing & transport

- Pairing requires explicit confirmation on both ends (out-of-band code or
  on-screen approval), producing per-device long-term keys.
- All device traffic runs over QUIC with TLS 1.3 (rustls); QUIC gives
  multiplexed streams (control, input, video, files, clipboard) with
  bounded latency and built-in encryption — no custom crypto.
- `quinn` and rustls provide the transport. Unauthenticated connections
  can request pairing and metadata. They cannot start desktop sessions.

### Streaming (M2)

- No custom codec. Hardware H.264/HEVC/AV1 encode via the platform API
  (Windows: Media Foundation; Linux: VAAPI; macOS: VideoToolbox).
- Transport decision pending validation: WebRTC (`str0m` or `webrtc-rs`,
  battle-tested congestion control/ICE) versus raw QUIC datagrams (simpler,
  LAN-only, no ICE needed). Since Relay is LAN-first, QUIC datagrams are a
  strong candidate; WebRTC remains the fallback if congestion control
  matters for congested Wi-Fi.
- Capture candidates: Windows Graphics Capture (Windows 11 native,
  hardware-friendly); `scrap`/`xcap` for Linux; ScreenCaptureKit for macOS.

### Input & monitors (M2/M3)

- Input injection per platform behind a common trait; Windows via
  `uInput`/`SendInput` (avoid legacy `keybd_event`).
- Monitor assignment maps a remote session to a physical monitor rect; the
  pointer-crossing handoff suspends/resumes input redirection per monitor.

### Power, terminal, services (M5)

- Windows power: `Shutdown`/`ExitWindowsEx` via the `windows` crate;
  Wake-on-LAN: magic packet over UDP broadcast.
- Linux: `shutdown`/`systemctl` for power; systemd unit + Docker management
  over the control channel (no SSH dependency).

Management requests use a separate authenticated connection to the existing
agent endpoint. The host checks a locally stored, per-controller grant for
each operation. The shell uses bounded line input and output over the encrypted
connection, with periodic trust and grant checks. It is a pipe-based shell and
does not provide a terminal emulator or PTY. Linux service actions use fixed
argument lists with validated names. Wake-on-LAN sends a local UDP magic packet.

### Persistence

- Identity, trust and pending pairing records currently live in role-specific
  JSON files. Writes use atomic replacement and cross-process locks. SQLite
  remains an option for future settings, monitor assignments and libraries.

### File exchange and libraries

Desktop protocol version 4 uses separate QUIC streams for scoped library
requests, file data and transfer receipts. A host configures read-only roots
locally. Browsing accepts relative paths under a library ID and never exposes
the host's absolute paths. Downloads and direct sends land in Relay Inbox.

Direct transfers checkpoint verified prefixes locally. Offering the same
file again to the same authenticated peer resumes from a verified checkpoint.
Library downloads restart from the beginning. Copied regular files can also
sync when both parties separately enable clipboard files. Files received in
Relay Inbox are excluded from automatic clipboard forwarding.

## Open questions (tracked, not blocking)

1. `mdns-sd` vs alternatives on Windows firewall behaviour — validate in M1.
2. QUIC datagram streaming vs WebRTC for LAN — validate in M2 with latency
   measurements on the target network.
3. `rusqlite` vs `tauri-plugin-sql` — decide at M1 start.
4. Secret storage: plain SQLite vs OS keyring (Windows Credential Manager /
   libsecret) — decide before pairing keys ship.
5. App icon/branding final design — M6.

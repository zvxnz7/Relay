# Relay

A premium, local-first desktop application for controlling and managing
personal computers over a local network.

Relay combines the ideas of AnyDesk (remote desktop), Logitech Flow
(seamless input sharing), Moonlight (low-latency streaming) and a network
device dashboard — in one application, for your own machines, with no cloud,
no subscriptions and no accounts.

**Status:** Relay supports foreground pairing, desktop sessions, file exchange,
clipboard, audio and authorized system management. Windows supports input
routing between assigned monitors. Linux can host an X11 display or a private
virtual terminal without a monitor. Android and iOS controller sources share
the Rust networking core. See [PROGRESS.md](PROGRESS.md) for verified
configurations and remaining hardware checks.

The [mobile build guide](apps/mobile/README.md) covers native prerequisites and
pairing. Android native compilation passed for arm64 and x86_64. iOS builds and
physical-device behavior still need validation.

## Connect two PCs on a LAN

1. On the host, open **Devices → Start pairing service**. On the controller,
   select the nearby computer or enter the host's Relay ID under **Devices**.
2. Check that the codes match. On the host choose **Pair and allow access**
   only for a trusted controller. This permits control of all current screens,
   clipboard sync and file transfers whenever Relay is running. **Approve**
   alone saves the pairing without sharing screens.
3. On the controller choose **Codes match · Connect**. The two confirmations
   can happen in either order while the code is valid. Next time, click
   **Connect** in Overview. For an existing pairing, use **Devices → Trusted
   controllers → Enable unattended access** once on the host.

Disable unattended access on the host to stop sharing or revoke the pairing
to remove trust. Windows viewers request keyboard and mouse control by
default. Turn it off under **Remote Desktop** for a particular computer to
remember view-only mode for Quick Connect. Press **Ctrl + Alt + Shift + F12**
for emergency recovery.

## Product capabilities

- Automatic network device discovery (mDNS) and secure pairing
- Low-latency, hardware-accelerated remote desktop streaming
- Remote keyboard and mouse control with input redirection
- Remote desktops assigned to individual physical monitors
- Configurable global shortcuts + emergency "restore local input"
- Remote shutdown, restart, sleep and Wake-on-LAN
- Remote file explorer, drag-and-drop transfers, shared libraries
- Shared clipboard (text, images, files)
- Remote audio streaming
- CPU / RAM / disk / temperature / network monitoring
- Remote terminal access
- Linux Docker and systemd service management

Host permissions are granted locally and independently. Physical multi-monitor
handoff, GPU latency and audio devices still need validation on real hardware.
Linux viewer-side input suppression and Wayland capture are unsupported.
Desktop support is limited to Windows and Linux. See
[docs/PLATFORMS.md](docs/PLATFORMS.md) for platform limitations.

## Technology stack

| Layer           | Technology                              |
| --------------- | --------------------------------------- |
| Desktop runtime | Tauri 2                                 |
| Backend         | Rust, Tokio, role-specific JSON storage |
| Frontend        | React 19, TypeScript, Vite              |
| Styling         | Tailwind CSS 4, shadcn/ui, Lucide icons |
| State           | React hooks and shared session context  |
| Tests           | Vitest + Testing Library, `cargo test`  |

## Prerequisites

- Windows 10/11 with the WebView2 runtime
  (preinstalled on Windows 11)
- [Node.js](https://nodejs.org) 22.12+ and npm
- [Rust](https://rustup.rs) (stable, `x86_64-pc-windows-msvc`)
- Microsoft C++ Build Tools (Visual Studio Build Tools workload)

The desktop installer includes its FFmpeg runtime. For development, run
`node scripts/prepare-media.mjs` once from the repository root before
`npm run tauri dev`. Desktop builds prepare it automatically.

The Linux desktop requires the Tauri 2 WebKitGTK and GTK development
dependencies. On Ubuntu, install the Tauri prerequisites for your release,
including `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`,
`librsvg2-dev` and `patchelf`. Linux desktop packages use the system
WebKitGTK runtime.

## Install a package

Build the Windows installer with `npm run tauri build -- --bundles nsis`.
The installer is written under `target/release/bundle/nsis/`. Update signatures
require the configured release signing key. Windows code signing is separate.
The provided Linux packages target Ubuntu 24.04 amd64. On Ubuntu, build the desktop package with
`npm run tauri build -- --bundles deb` and install the generated package
from `target/release/bundle/deb/` with `sudo apt install ./PACKAGE.deb`.
Packages do not start a service or change firewall settings.

Optional login startup, tray operation, and separately installed headless
services are described in [Installation and background operation](docs/INSTALLATION.md).
Background operation is disabled by default.
Signed GitHub update setup is described in [Desktop updates](docs/UPDATES.md).
Media runtime licensing and source information are in
[Third-party media](docs/THIRD_PARTY_MEDIA.md).
The update channel is disabled until a release repository and signing key are
configured.

To package the foreground Linux agent, run
`cargo build --locked --release -p relay-agent --features desktop`, followed
by `sh scripts/package-agent-deb.sh target/release/relay-agent target/release/bundle/deb`.
The package includes dependencies for a private headless display. Optional
system audio requires PulseAudio utilities and an accessible audio server.

## Getting started

### Headless Linux hosts

Relay can start a private, foreground X11 display with a terminal on a Linux
server. It requires Xvfb, xauth, xterm and FFmpeg with an H.264 encoder. On
Ubuntu, install the packages with `sudo apt install xvfb xauth xterm ffmpeg`.
Build the agent with `cargo build --locked -p relay-agent --features desktop`.
Use a current stable Rust toolchain.

On Linux run the following from the repository root.

```bash
./target/debug/relay-agent --bind 0.0.0.0:51821 headless --control --clipboard --files
```

In Relay on Windows, open **Devices**. Select the discovered server or add
its reachable IP and pairing port, such as `192.168.1.191:51820`, then
choose **Pair**. In a second SSH terminal on Linux, run
`./target/debug/relay-agent pair list`. Compare the displayed code with
Windows and run `./target/debug/relay-agent pair approve <REQUEST_ID>`
only if they match. Confirm the matching code on Windows too. Once paired,
`./target/debug/relay-agent trust list` shows the controller fingerprint.
Enter that fingerprint at the original SSH prompt.

On Windows, open the paired computer's desktop, select a local monitor and
enable the permissions you want. The default streaming address is the pairing
port plus one, such as `192.168.1.191:51821`. Edit it for your LAN or VPN
if needed. Omit Linux permission flags to disable those capabilities. Both
UDP ports must be reachable through the network and host firewall.

The virtual display defaults to 1280 × 720 and exists for the session. Use
`headless --size 1920x1080` to select an even-sized resolution, including 4K
up to 3840 × 2160. To launch a specific graphical application, pass its
absolute executable path and repeat `--app-arg=VALUE` for its arguments.
For example, `headless --application /usr/bin/xterm --app-arg=-ls` starts
xterm as a login shell. The default application is xterm. Closing the
application or pressing Ctrl+C ends sharing.

Keyboard control grants access to the Linux account running the agent,
including its files and shell permissions. Use a dedicated account for
testing. Xvfb separates the display from other displays and does not sandbox
commands. Application arguments are visible to other users of the host, so do
not include secrets. The agent requires no physical monitor or desktop
environment. Normal `share --monitor` remains available for an existing X11
desktop.

For an automated, loopback-only Linux check, install `xclip` as well and run
`python3 scripts/test-headless-linux.py` as an unprivileged user. The test
creates temporary homes and virtual displays, then checks video, a file and
clipboard exchange. It also verifies pointer movement on the private display.

An additional opt-in recovery test starts a host inside a private Xvfb display,
interrupts its connection and verifies that the same pinned controller can
receive video after reconnecting.

```sh
RELAY_TEST_PRIVATE_XVFB=1 xvfb-run -a -s '-screen 0 1280x720x24 -nolisten tcp -noreset -fp built-ins' \
  cargo test --locked -p relay-agent --features desktop --lib \
  desktop::lan_test::isolated_reconnect -- --ignored --exact --nocapture
```

```sh
npm install          # install frontend dependencies
npm run tauri dev    # run the desktop app with hot reload
```

Useful scripts:

| Command                                   | Purpose                                     |
| ----------------------------------------- | ------------------------------------------- |
| `npm run tauri dev`                       | Run the desktop application                 |
| `npm run dev`                             | Frontend only, in a browser (no Tauri APIs) |
| `npm run build`                           | Production frontend build                   |
| `npm run typecheck`                       | TypeScript check                            |
| `npm run lint` / `npm run lint:fix`       | ESLint                                      |
| `npm run format` / `npm run format:check` | Prettier                                    |
| `npm test`                                | Vitest suite                                |
| `npm run check`                           | typecheck + lint + format check + tests     |

Rust checks (run inside `src-tauri/`):

```sh
cargo check --all-targets
cargo fmt
cargo clippy --all-targets
cargo test
```

## Combined desktop app

Run the app from this folder. On the host, create a private one-use invitation
in Devices. Paste it into Devices on the controller to pair later. The host
starts its pairing service when creating the invitation. The six-digit
comparison flow remains available. Paired trust survives restarts and can be
revoked on either computer.

In Remote Desktop, choose whether to share a display or view another
computer. Select the paired peer and enable only the permissions both
endpoints should grant. Start the host session before connecting the viewer.
Enable **Allow repeat connections** on the host to leave a display available
to the selected paired controller until sharing stops or Relay closes. The
controller can connect later. The viewer fills the selected physical monitor.
On Windows, input is routed
while the pointer is on that monitor. Ctrl+Alt+Shift+F12 ends input routing.
Use **Shortcuts** to configure next and previous assigned-monitor switching.
The defaults are Ctrl+Alt+F9 and Ctrl+Alt+F10. These shortcuts require a
Windows controller.

To share several host displays, start one session per display on distinct UDP
ports, using the same paired controller. Connect each viewer to its matching
port. Clipboard and audio can each be enabled on one shared display.
An interrupted connection releases input and retries for up to 60 seconds
with the same pinned identity. Stop the session to cancel recovery.
Linux can host X11 displays, including the private headless display. Linux
viewer input suppression and Wayland capture are unsupported.

The native crates share Cargo.lock and target/ with the desktop. Native
FFmpeg is optional for the standalone renderer demo. See
[renderer setup](crates/relay-render/README.md).

## Workspace scope

The root Cargo workspace contains the desktop, native engines and a foreground
agent. The root Cargo.lock covers all workspace members. Discovery and
pairing use UDP 51820 by default, and desktop sessions use UDP 51821. A custom
pairing address can be added in Devices. The Linux share command uses the
preceding port for pairing.

## Project structure

```
src/            React frontend (pages, components, lib, hooks, styles)
src-tauri/      Rust backend (Tauri 2 application + commands)
docs/           product, architecture, security, roadmap, decisions
AGENTS.md       engineering instructions for agents and contributors
PROGRESS.md     milestone log
TASKS.md        backlog
```

## Documentation

Start with the [user guide](docs/USER_GUIDE.md) and
[troubleshooting](docs/TROUBLESHOOTING.md).

- [docs/PRODUCT.md](docs/PRODUCT.md) — vision, features, UX principles
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — stack and system design
- [docs/SECURITY.md](docs/SECURITY.md) — pairing, encryption, permissions
- [docs/ROADMAP.md](docs/ROADMAP.md) — milestone plan
- [docs/DECISIONS.md](docs/DECISIONS.md) — decision log

## License

Personal use. No license has been chosen yet; see
[docs/DECISIONS.md](docs/DECISIONS.md).

# Shared files

On the host, open **Files** and add an absolute folder path and a display name.
An authorized desktop session with file exchange enabled can browse and
download from these read-only libraries. The agent also supports
`relay-agent libraries list`, `libraries add NAME PATH`, and
`libraries remove ID` using the host's data directory.

Drop local files onto the Files page during a connected file session, or enter
an absolute path. Interrupted direct transfers resume when the same file is
sent again to the same peer. Copied regular files sync only when both sides
enable **Copied files**, **Shared clipboard**, and **File exchange**. The
receiving host asks for local paste confirmation before requesting file contents.
Linux requires a graphical session with `zenity` for this confirmation. If the
dialog is unavailable or dismissed, the transfer is declined.

Download a shared file before dragging it from the Files page into a local
application. Drag-out is limited to files downloaded by the current Relay
process. Library downloads restart after interruption.

## System monitoring and management

Start the host in **Devices** and pair the controller. On the host, open
**System Monitor** and save the desired permissions for that controller.
Select the host on the controller's System Monitor page and enter its pairing
address. Metrics, shell, power, process listing, process termination and Linux
service permissions are independent.
The Devices page also offers confirmed sleep and a locally saved wake profile
for one-click Wake-on-LAN.

On a headless host, use `relay-agent management grant <fingerprint> --metrics
--terminal` with the same data directory as the running agent. Add
`--power`, `--services`, `--processes` or `--terminate-processes` only when
needed. Use `management revoke <fingerprint>` to remove the grant. Interactive
terminals use the host account's privileges and support PowerShell, Command
Prompt or Bash where available. Each tab has an independent session.

The monitor samples at a configurable interval and keeps a bounded chart
history. GPU and battery readings appear when supported by the host. Process
termination requires a separate permission and checks the process creation
identity before acting. Power schedules are cancelled when the agent stops.

## Self-hosted internet connections

Relay supports opt-in self-hosted internet routes. See
[internet connectivity](docs/INTERNET.md) for deployment, pairing and
headless Linux instructions.

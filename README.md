# Relay

A premium, local-first desktop application for controlling and managing
personal computers over a local network.

Relay combines the ideas of AnyDesk (remote desktop), Logitech Flow
(seamless input sharing), Moonlight (low-latency streaming) and a network
device dashboard — in one application, for your own machines, with no cloud,
no subscriptions and no accounts.

**Status:** foundation milestone complete (v0.1.0). The application shell,
navigation, design system and documentation are in place; networking,
streaming and device features land in upcoming milestones (see
[docs/ROADMAP.md](docs/ROADMAP.md)).

## Planned capabilities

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

Implemented today: the application shell with nine pages, working
navigation, dark/light/system theming, real host information (hostname,
OS, architecture, version) and the real local monitor layout.

## Technology stack

| Layer           | Technology                                 |
| --------------- | ------------------------------------------ |
| Desktop runtime | Tauri 2                                    |
| Backend         | Rust (Tokio, SQLite planned)               |
| Frontend        | React 19, TypeScript, Vite                 |
| Styling         | Tailwind CSS 4, shadcn/ui, Lucide icons    |
| State           | Zustand (planned for device/session state) |
| Tests           | Vitest + Testing Library, `cargo test`     |

## Prerequisites

- Windows 10/11 (x86_64 or aarch64) with the WebView2 runtime
  (preinstalled on Windows 11)
- [Node.js](https://nodejs.org) 22.12+ and npm
- [Rust](https://rustup.rs) (stable, `x86_64-pc-windows-msvc`)
- Microsoft C++ Build Tools (Visual Studio Build Tools workload)

## Getting started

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

Run the app from this folder. No sibling checkout or second process is
required. Settings → Local compatibility → Check this computer uses the
media, input and rendering libraries to validate the attached display
layout and reports file and clipboard limits. Remote sessions remain disabled.

The five native crates share Cargo.lock and target/ with the desktop.
Native FFmpeg is optional for the standalone renderer demo. See
[renderer setup](crates/relay-render/README.md).

## Workspace scope

The default desktop build runs locally. The root Cargo workspace also
contains unfinished discovery and pairing prototypes under `crates/`.
The desktop integration is gated by the off-by-default
`experimental-devices` feature. Keep it disabled pending review.
The root Cargo.lock covers all workspace members.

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

- [docs/PRODUCT.md](docs/PRODUCT.md) — vision, features, UX principles
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — stack and system design
- [docs/SECURITY.md](docs/SECURITY.md) — pairing, encryption, permissions
- [docs/ROADMAP.md](docs/ROADMAP.md) — milestone plan
- [docs/DECISIONS.md](docs/DECISIONS.md) — decision log

## License

Personal use. No license has been chosen yet; see
[docs/DECISIONS.md](docs/DECISIONS.md).

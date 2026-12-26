# PROGRESS.md — Relay milestone log

Append-only log of what was built and verified. Newest entries first.

---

## Task 007 — Clipboard and file transfer engines (2026-12-27)

- Added standalone `relay-clipboard` and `relay-files` crates with explicit
  clipboard activation, scoped shares, verified streaming transfers and bounded
  scheduling. The crate READMEs describe integration and security requirements.
- Windows tests passed for both crates. Linux tests and an isolated X11
  clipboard round trip passed on `zvserver`. Native Wayland and Windows
  interactive clipboard validation remain open.
- Local transfer measurements are in `crates/relay-files/benchmarks/windows.md`.
  Transport and frontend integration remain open.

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

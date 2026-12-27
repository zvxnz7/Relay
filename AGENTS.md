# AGENTS.md — Engineering instructions for Relay

This file is the persistent instruction set for every AI agent (and human)
working on Relay. Read it before changing anything. It does not expire;
update it when a convention changes.

## What Relay is

A premium, local-first desktop application (Tauri 2 + React) for controlling
and managing personal computers over a local network: discovery and pairing,
remote desktop streaming with input redirection, file transfer, shared
clipboard, system monitoring, remote terminal and power control. Personal
use only — no cloud, no subscriptions, no external accounts.

## Commands

Run these from the repository root. They are the definition of "done" for
any code change.

| Task                          | Command                                       |
| ----------------------------- | --------------------------------------------- |
| Desktop app (dev, hot reload) | `npm run tauri dev`                           |
| Frontend only (browser)       | `npm run dev`                                 |
| Production frontend build     | `npm run build`                               |
| Type check                    | `npm run typecheck`                           |
| Lint (ESLint)                 | `npm run lint`                                |
| Format (Prettier)             | `npm run format`                              |
| Check formatting              | `npm run format:check`                        |
| Frontend tests (Vitest)       | `npm test`                                    |
| All frontend checks           | `npm run check`                               |
| Rust check                    | `cargo check --all-targets` (in `src-tauri`)  |
| Rust format                   | `cargo fmt` (in `src-tauri`)                  |
| Rust lint                     | `cargo clippy --all-targets` (in `src-tauri`) |
| Rust tests                    | `cargo test` (in `src-tauri`)                 |

Before declaring any task complete: `npm run format`, `npm run typecheck`,
`npm run lint`, `npm test`, `cargo fmt`, `cargo clippy --all-targets`,
`cargo test`, and a successful `npm run tauri dev` launch when UI or shell
behaviour changed. Fix errors your changes introduced.

## Repository layout

```
src/                    React frontend
  app components        src/components/** (layout/, ui/ = shadcn)
  pages                 src/pages/** (one file per navigation page)
  shared logic          src/lib/** (nav model, tauri helpers, formatting)
  hooks                 src/hooks/** (data-loading hooks with explicit states)
  styles                src/styles/globals.css (all design tokens live here)
  tests                 src/__tests__/** + src/test/setup.ts
src-tauri/              Rust backend (Tauri 2)
  src/main.rs           binary entry → relay_lib::run()
  src/lib.rs            builder, plugin + command registration
  src/commands/**       Tauri commands grouped by domain
  src/error.rs          AppError shared by all commands
  capabilities/         Tauri permission capabilities (least privilege)
docs/                   product, architecture, security, roadmap, decisions
PROGRESS.md             milestone log (append, never rewrite history)
TASKS.md                backlog with statuses
```

## Engineering rules

1. Real, maintainable, modular code. No placeholders that pretend to work.
2. Separate platform-specific code from shared logic (Rust `cfg` modules,
   thin platform adapters; never inline OS checks into UI code).
3. Do not fake functionality. If a feature is not built, label it clearly
   (e.g. "Planned" badges, disabled actions with explanatory tooltips).
4. Do not invent connected devices. The UI shows only what the backend
   reports.
5. Do not silently ignore errors. Rust commands return
   `Result<T, AppError>`; frontend hooks expose loading/ready/error states
   and render them.
6. Use established libraries. Prefer crates/packages with real adoption
   over hand-rolled equivalents. No custom cryptography and no custom video
   codecs — pick proven ones and validate platform compatibility first.
7. Require explicit authenticated pairing before remote access. Never expose
   unauthenticated remote-control endpoints. Encrypt all device
   communications.
8. Never disable security features (CSP, capabilities, TLS) or modify
   firewall settings without explicit approval.
9. Run formatting, compilation, linting and tests after implementation
   (see Commands above).
10. No destructive Git operations (`reset --hard`, force push, rebase over
    others' work) and no pushing to external repositories unless asked.
11. Do not expand the current task without approval. Record ideas in
    TASKS.md instead.
12. Desktop support is Windows and Linux. Android and iOS are foreground
    controllers only. Do not add a macOS desktop target.
13. Preserve version 8 desktop interoperability for mobile and existing peers.
    Negotiate optional capabilities explicitly and test both endpoints' consent.

## Conventions

### TypeScript / React

- Strict TS (`noUncheckedIndexedAccess`, `verbatimModuleSyntax`). Use
  `import type` for type-only imports.
- Path alias `@/` → `src/`. Never relative-import across feature areas
  (`../../..`).
- One page per file in `src/pages/`, named `XxxPage`, default-export-free
  (named exports only).
- Navigation is driven by `src/lib/nav.ts` (single source of truth).
- UI primitives come from shadcn/ui in `src/components/ui/` — do not
  hand-roll buttons, cards, dialogs.
- All colours, radii and fonts resolve through design tokens in
  `src/styles/globals.css`. Never hard-code hex colours in components.
- Theming: `next-themes` (`attribute="class"`, dark default, light + system
  supported). Zustand is the state library for future milestones.
- Data hooks follow the `{ status: "loading" | "ready" | "error" }` pattern
  used in `src/hooks/`.

### Rust / Tauri

- Commands live in `src-tauri/src/commands/<domain>.rs`, registered in
  `src/lib.rs` via `tauri::generate_handler!`.
- Commands return `Result<T, AppError>` (`src-tauri/src/error.rs`). The
  serialised error shape is `{ kind, message }` — keep it stable.
- Shared state (when introduced) goes through `tauri::State` with a clearly
  named struct; avoid globals.
- Platform code behind `#[cfg(windows)]` / `#[cfg(target_os = ...)]`
  modules with a common trait or function signature.
- Every non-trivial command gets unit tests in the same file.

### Security

- Tauri capabilities in `src-tauri/capabilities/` stay least-privilege; add
  only the permissions a feature actually needs.
- The CSP in `src-tauri/tauri.conf.json` must keep evolving with new
  asset/endpoint needs — never blanket-widen it.
- See `docs/SECURITY.md` for the pairing, transport and storage rules.

### Git

- Small, focused commits with imperative messages.
- Update `PROGRESS.md` at milestone completion; keep `TASKS.md` statuses
  current.
- Record notable choices in `docs/DECISIONS.md` (ADR-style, append).

## Documentation map

- `README.md` — what Relay is, how to run it.
- `docs/PRODUCT.md` — vision, features, UX principles.
- `docs/ARCHITECTURE.md` — stack, structure, planned runtime design.
- `docs/SECURITY.md` — pairing, encryption, permissions, storage.
- `docs/ROADMAP.md` — milestones and ordering.
- `docs/DECISIONS.md` — decision log with rationale.
- `PROGRESS.md` / `TASKS.md` — status and backlog.

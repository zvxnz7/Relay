# Parallel development assignments

Each Luna session owns one assignment below. Work in a separate Git worktree
and branch based on `master`. Read `AGENTS.md`, `REMAINING_TASKS.md` and the
architecture and security documentation first. Do not edit the main checkout,
merge other branches, push, or repeat another assignment. Commit your work on
your own branch and report the commit hash, checks and blockers to the
integration session. The integration session owns the shared checklist and
final merge. Append milestone notes in a separate file under `docs/milestones/`
so concurrent sessions do not edit the same progress log.

## Luna 1 — Task 014, mobile controllers

Branch `luna/task014`, worktree `C:\Projects\Relay-mobile`.

Build the iOS and Android controller architecture and implement as much of
Task 014 as can be genuinely verified. Reuse the Rust identity, pairing and
transport crates. Keep mobile code under `apps/mobile/` where practical.
Implement secure credential storage, trusted connections, touch input and
controller workflows with honest platform capability reporting. Do not add
macOS desktop support or change the desktop streaming protocol independently.
Coordinate any required shared protocol changes with Luna 2 and the
integration session. Run available platform checks and record SDK or device
blockers explicitly. Do not create standalone release artifacts.

## Luna 2 — Task 015, advanced remote desktop

Branch `luna/task015`, worktree `C:\Projects\Relay-streaming`.

Own the media, capture, rendering and desktop streaming implementation. Start
from existing codecs and platform capabilities. Add standards-based codec
negotiation, pacing and quality controls where supported, with H.264 fallback.
Cover multiple displays and sessions, persistent assignments, input and
headless limitations as practical. Do not implement custom codecs. Coordinate
wire changes with Luna 1 and the integration session before changing shared
protocol types. Test real capabilities and report hardware limitations.

## Luna 3 — Task 016, polish and release readiness

Branch `luna/task016`, worktree `C:\Projects\Relay-polish`.

Own desktop accessibility, keyboard navigation, English and Polish
localization, responsive layouts, onboarding, consistent errors, diagnostics,
non-sensitive settings import/export and migration, plus release and user
documentation. Preserve the existing pairing and signed update flows. Avoid
editing mobile code or media internals. Do not build installers or publish
releases. Run available checks, document unverified release work and report
your commit to the integration session.

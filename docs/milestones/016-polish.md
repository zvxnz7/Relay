# Task 016 polish

## Delivered

- Added English and Polish preferences for the application shell, navigation, onboarding, settings and most management pages. Application-owned strings use a local dictionary. User content is left unchanged.
- Added a keyboard skip link, accessible names for compact navigation and a compact sidebar for narrow windows. The desktop minimum size is 720 by 540 pixels.
- Added local settings transfer for theme and language. The import is bounded to 4 KiB, validates every field and requires a review before applying it.
- Added a manually generated diagnostic report with a narrow allowlist. It can be copied after review and is never uploaded automatically.
- Added tests for locale persistence, fallback text, settings migration and validation, and diagnostic privacy.

## Using the new controls

Open **Settings** to choose English or Polish. Relay remembers the choice on this computer. Use **Import and export** to display the JSON for the current theme and language. Copy it to another installation, paste it or choose a JSON file there, and select **Review import**. Check the preview and apply it. Pairings, credentials, permissions, saved connections and update configuration are never transferred.

The current settings format is version 1. Version 0 documents containing a language field are migrated to version 1 during import. Unknown fields, versions and values are rejected.

Use **Diagnostics → Create diagnostic report** to inspect a local report. It contains the app version, a limited platform and architecture, theme, language and numeric capability values. Hostnames, addresses, identities, paths, credentials, clipboard contents and logs are excluded. Copying is explicit.

## Security and release review

Settings import accepts only the enumerated theme and locale values. It cannot grant permissions or establish trust. Diagnostic fields are selected individually instead of serializing backend responses. See the [dependency review](016-dependency-review.md) for the locked license inventory and release obligations.

The npm advisory check reported zero findings on 2026-12-27. The baseline Windows Rust audit reported seven ZIP vulnerability advisories in zip 4.6.1 and unmaintained bincode and chrono. The integration branch upgrades the updater dependency to resolve the ZIP findings. Re-run the Rust audit on the final merged lockfile and separately on Linux before a release. The previous baseline is not a clean release audit.

The updater requires a real release public key, endpoint and a signed release. The checked-in configuration does not provide those. Production installers, mobile release builds and stable artifacts were not created in this task.

## Validation

- Frontend formatting, type checking, ESLint, all 41 Vitest tests and the production frontend build passed on Windows.
- Rust formatting and strict workspace Clippy passed on Windows. Workspace tests were launched and were still compiling when this milestone was committed.
- The frontend build warns about a JavaScript chunk over 500 kB. Vitest reports that canvas is unavailable in jsdom.
- Private desktop launch and Linux desktop validation should be repeated on the integrated branch. No physical input was used for this milestone.

## Limits

Some dynamically supplied text, backend errors and the Remote Desktop page remain in English. Complete translation of these surfaces requires work in the streaming integration. The layout changes were covered by automated checks, with physical display and screen reader checks still needed. Settings transfer deliberately excludes device-specific state.

## Release notes

This milestone adds language selection, keyboard navigation improvements, compact navigation, reviewed settings transfer and opt-in local diagnostics. The existing remembered-connection workflow and update verification remain in place.

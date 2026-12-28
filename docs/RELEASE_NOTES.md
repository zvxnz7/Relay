# Relay development preview

This describes the current 0.2.0 development source. It is not a published or
signed release announcement. See the [user guide](USER_GUIDE.md) for setup.

## What's new

- Open a trusted direct connection from Overview. Find session actions at
  the top of each Remote Desktop card and review permissions in a compact list.
- Relay sends completed video packets and presents decoded frames on codec
  notifications. The viewer submits incoming packets immediately when the
  decoder has capacity. Capture rate limits and authorization are unchanged.
- Remote Desktop shows measured sent or presented FPS after a sampling
  interval. Static screens can show a low rate because Relay repeats unchanged
  content only occasionally. This counter does not measure input latency.

- Connect to an explicitly authorized host from **Devices** in one click.
  Choose a shared screen or cycle screens with Ctrl+Alt+Page Up/Down on
  Windows in full-monitor mode. Relay IDs now use nine decimal digits.
- Choose a resizable window or a full monitor before connecting. Arrow keys
  move between available screens on the physical display map.
- Desktop installers include FFmpeg. Windows packages also include the
  offline WebView2 installer. Hardware encoding is preferred when available,
  with OpenH264 as the bundled software fallback.
- Improved Windows pointer routing by anchoring the local cursor while
  forwarding relative motion. Physical multi-monitor validation remains pending.
- Automatic video decoding falls back to software after a hardware failure.
  Linux systems without an accessible GPU use software decoding immediately.

- Pair computers using a private, single-use invitation or compare a code on
  both endpoints. Save a connection and explicitly remember host access to
  reconnect without repeating approval on both computers. Either side can
  end a session, and the host can revoke a paired controller.
- Pair by a persistent host device ID using discovery or a reachable address.
  Device pairing and remembered access remain saved until revoked.
- Assign remote desktops to local monitors on Windows. The emergency chord
  Ctrl+Alt+Shift+F12 releases local input. Linux viewers remain view-only.
  Linux hosts can share X11 or start a private, monitorless Xvfb desktop.
- Select streaming profiles and keyboard letter mapping. H.264 remains the
  baseline, and HEVC or AV1 can be selected when the viewer supports it and a
  host hardware encoder passes a probe. Actual performance depends on the
  FFmpeg build, drivers and hardware.
- Use authorized clipboard, file and audio sessions. File drops ask for a
  destination when several eligible sessions are connected. Shared libraries
  remain read-only, and received files go to Relay Inbox.
- View system metrics and use separately authorized terminals, power controls,
  process actions and server administration. Administration includes
  platform-dependent Docker, Compose, service and scheduled-task tools.
- Configure optional login and tray operation, English or Polish, theme,
  reviewed settings transfer and a local diagnostic report. Signed desktop
  updates are available only in a configured release build.
- Android and iOS controller source provides foreground access to paired hosts,
  including desktop input, clipboard text and images, individual file
  transfers, monitoring and a basic terminal. Android native compilation
  passed. iOS builds and physical devices still need validation. The phones do
  not host desktops.

## Upgrading and security

Desktop peers use version 8 by default and negotiate version 9 for optional
gamepad forwarding. Update both ends together if older builds cannot negotiate a session. Existing
pairing identities and trust records remain usable. Legacy display assignments
or monitors whose identities changed must be selected and saved again.
Existing saved streaming requests default to automatic settings.

Portable settings contain only theme and language. Version 0 settings are
migrated on import after review, and unknown fields or values are rejected.
Pairings, permissions, saved connections and update configuration are excluded.
Diagnostics are generated locally from a limited set of fields and copied only
when requested.

Pairing does not grant management access. Enable permissions separately on the
host and controller where applicable. A terminal, remote keyboard or server
administration grant can expose the host account's capabilities. Keep pairing
invitations, relay tickets and tokens private. Optional self-hosted relays can
observe connection metadata. Relay does not change firewall settings.

## Distribution and validation

The desktop updater requires a configured GitHub repository, an embedded
public key and a matching signed artifact. Development and unconfigured builds
do not contact GitHub. Linux in-app updates require an AppImage. Update Debian
packages through the system package manager and update the separate headless
agent separately. See [signed updates](UPDATES.md).

This review did not publish or verify a signed release, its `latest.json`,
installer signatures, a real upgrade or a store-ready mobile artifact. The
updater rejects downgrades. Manual recovery was not tested. Windows NSIS,
Linux Debian/AppImage, Android APK and iOS archive
artifacts require target-specific build and installation checks. No mobile
release signing credentials are included.

Physical multi-monitor routing, GPU encoding and decoding, sustained 4K or
high-refresh performance, audio devices, independent-network relay deployment
and mobile hardware behavior remain unverified. See the
[streaming](milestones/015-streaming.md) and
[mobile](milestones/014-mobile.md) milestone notes for test scope.

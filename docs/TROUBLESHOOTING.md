# Troubleshooting

## A device does not appear

Check that the host's pairing service is running in **Devices**. Discovery
requires mDNS on the local network. Add the reachable IP and pairing port
manually when discovery is unavailable. VPNs and routed networks often do not
forward mDNS. Relay does not modify firewall rules. Review the network policy
for the pairing and desktop UDP ports with the device administrator.

## Pairing fails

Check the full IP and port, the host status and the pending request on the
host. Compare the six-digit codes on both machines. Requests expire after two
minutes. A changed certificate requires removing the old trust record and
pairing again. Never approve a code that does not match.

## Desktop connects without video

Enable unattended access on the host or start sharing in Remote Desktop.
Check that the selected desktop UDP port is reachable. Desktop installers
include FFmpeg. For development, run `node scripts/prepare-media.mjs` from
the repository root. `RELAY_FFMPEG` can override the runtime for diagnostics.
Check the host's capture permissions and the session error shown in Relay.
On Linux, use an authorized X11 session or the headless display. See
[platform support](PLATFORMS.md) for Wayland and controller limitations.

## Input or clipboard does not work

Enable the relevant permission on both sides. Windows input routing starts
when the pointer enters the assigned monitor. Ctrl+Alt+Shift+F12 ends input
routing. Copied files require a separate permission and receiver approval.
An interrupted session discards queued clipboard and file operations.

## Background and service errors

Inspect the tray and **Devices** host status. Check that another process is
not using the same port. Use the service status and log commands in
[installation](INSTALLATION.md). Service accounts have separate identities
and grants. Interactive sharing requires an active user session.

## Collecting a report

Record the Relay version, operating system, affected feature and the visible
error. Remove pairing codes, private keys, clipboard contents, file names and
public addresses before sharing logs. Relay does not upload diagnostics
automatically.

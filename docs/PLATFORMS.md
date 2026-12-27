# Platform support

## Windows

Windows is the primary controller platform. The desktop uses native monitor
enumeration, a single input hook, an emergency release chord and registered
switching shortcuts. Host capture and injection use Windows platform adapters.
FFmpeg must be installed and accessible to the application. The NSIS installer
is unsigned and does not bundle FFmpeg.

The Windows build and application launch have been tested. Physical
multi-monitor handoff, GPU capture and encoding latency, audio devices and
actual power transitions still require hardware validation.

## Linux

Ubuntu 24.04 amd64 packages are available for the Tauri desktop and the
foreground agent. The built binaries require glibc 2.39 or newer. The desktop
requires WebKitGTK. The agent can share an authorized X11
display or start a private Xvfb terminal. The agent package depends on FFmpeg,
Xvfb, xauth and xterm. PulseAudio-compatible utilities and a running audio
server are needed for optional audio.

Linux viewer-side input suppression is unsupported, so the viewer is
view-only. Wayland capture is not integrated into foreground sessions.
The headless display separates X11 windows from other displays. It grants
the controller shell access as the agent account and provides no process or
filesystem isolation.

To smoke-test the packaged desktop on an isolated X11 display, run
`sh scripts/test-ubuntu-desktop-x11.sh` on Ubuntu with the Relay desktop
package, WebKitGTK, Xvfb, xauth, xdotool, OpenSSL, D-Bus, setsid and Python 3
available. Set `RELAY_DESKTOP_BIN` to test an extracted executable instead of
`/usr/bin/relay`. The script uses a temporary home and private D-Bus session,
keeps WebKit sandboxing enabled, and checks for a window and web process.
It does not validate physical display behavior or GPU acceleration.

## macOS evaluation

macOS is not a supported build target. The current media, input and rendering
crates require Windows or Linux platform adapters. A macOS port needs
ScreenCaptureKit capture, VideoToolbox integration, native rendering and
input capture/injection, plus permission handling for Screen Recording,
Accessibility and Input Monitoring. Audio capture and clipboard file
behavior also need platform-specific validation.

Before shipping, validate both Apple Silicon and Intel targets as applicable,
test emergency input release and multi-display coordinates on real hardware,
and decide on signing and notarization. The current bundle identifier should
be reviewed before producing a macOS application bundle.

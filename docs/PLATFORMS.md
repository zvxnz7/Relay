# Platform support

## Windows

Windows is the primary controller platform. The desktop uses native monitor
enumeration, a single input hook, an emergency release chord and registered
switching shortcuts. Host capture and injection use Windows platform adapters.
The desktop installer bundles FFmpeg and the offline WebView2 installer.
Updater signatures use the release key. Windows code signing is separate.
Optional gamepad output requires an existing accessible ViGEmBus driver.

The Windows build and application launch have been tested. Physical
multi-monitor handoff, GPU capture and encoding latency, audio devices and
actual power transitions still require hardware validation.

## Linux

Packaging sources target Ubuntu 24.04 amd64 for the Tauri desktop and the
foreground agent. Those builds require glibc 2.39 or newer. The desktop
requires WebKitGTK. The agent can share an authorized X11
display or start a private Xvfb terminal. The agent package depends on FFmpeg,
Xvfb, xauth and xterm. PulseAudio-compatible utilities and a running audio
server are needed for optional audio.

Linux viewer-side input suppression is unsupported, so the viewer is
view-only. Wayland capture is not integrated into foreground sessions.
Optional gamepad forwarding uses existing evdev and uinput access.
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

## Platform scope

Relay supports Windows and Linux desktops. A macOS desktop port is outside the
project scope. Android and iOS controller sources are in `apps/mobile`.
Native compilation, signing and physical-device validation remain pending.
The iOS build requires Apple's macOS and Xcode toolchain. See the
[mobile build guide](../apps/mobile/README.md).

Self-hosted internet connectivity is implemented with independent network
validation outstanding.

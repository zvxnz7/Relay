# Relay user guide

## Pair two computers

1. On the host, open **Devices → Pairing invitation → Create invitation**.
   This starts the pairing service if needed. Send the invitation privately to
   the controller. It expires after 24 hours and can be used once.
2. On the controller, paste it into **Pair with an invitation** and select
   **Pair computer**. Discovery supplies the address when available. Otherwise
   enter the host's reachable IP and port, usually 51820. For an internet
   connection, add the host's internet ticket first.
3. On the host, open **Remote Desktop**, choose the paired controller and
   display, and enable **Remember access on this computer** if desired. Set
   the permissions and start sharing. Relay restores remembered access on
   launch. Stop sharing or revoke access in **Devices** to remove it.
4. On the controller, select the paired host in **Remote Desktop** and connect
   to the displayed port, usually 51821. A host with repeat connections enabled
   automatically waits for the next connection from that same controller.
   Keep **Remember this connection** enabled on the controller. After setup,
   use **Devices → Saved connections → Reconnect** to connect in one click.
   Pausing sharing retains remembered access for the next Relay launch.

The original six-digit comparison flow remains available through **Pair**.
You can also open **Devices → Pair using a device ID** and enter the host's
ID shown under **Host this computer**. Start the pairing service on the host
first. If discovery cannot find it, enter its reachable IP and pairing port.
Compare and approve the code on both computers once. The ID identifies the
host and does not grant access by itself.

Pairing and remembered access have no 24-hour expiry. The 24-hour limit applies
only to an unused invitation. Remembered access is stored locally, and the
host can revoke it in **Devices** or with **Stop sharing and revoke access**.
Use **Pause sharing** to retain it. Relay does not require an online account.

For headless hosts, `relay-agent pair invite` creates an invitation using the
agent's data directory. Use `relay-agent pair revoke-invite` to invalidate it.
Keep the invitation private. Anyone holding it can pair one controller before
it expires. Pairing alone grants no management permissions.

The host and controller must both enable each optional permission. Input,
clipboard, files, system audio and microphone forwarding can reveal or change
private information. Audio options include device selection, quality and
playback volume. System audio and microphone forwarding are mutually exclusive.
On Windows, Ctrl+Alt+Shift+F12 restores local input and ends routing.
Linux controllers can view sessions without input suppression.

For a viewer session with keyboard control, choose a **Keyboard letter
mapping** if the local and host keyboards use different QWERTY, QWERTZ or
AZERTY letter positions. Physical keys remain the default. Symbols and number
keys follow the host layout. Reconnect after changing the mapping.

## Manage a host

Use **System Monitor** to select a paired device. The host must grant each
management permission locally in **Devices**. A terminal runs as the host's
agent account and can execute arbitrary commands. Power actions and process
termination have separate grants and confirmation controls.

Use **Administration** for device groups, optional resource history and
alerts, and reviewed terminal shortcuts. Docker, Compose, Linux services,
Windows services and scheduled tasks are available from the remote host's
management panel with a separate advanced administration grant. See
[server administration](ADMINISTRATION.md).

Use **Files** during an authorized file session to browse explicitly shared
libraries or send selected files. Received files go to Relay Inbox. Clipboard
sync is opt-in and has no history. Copied files require an additional grant
and local paste approval on the receiver.

To forward a gamepad, enable **Gamepad forwarding** on both computers. One
session can use it at a time. Windows hosts need an existing accessible
ViGEmBus driver. Linux hosts need existing access to `/dev/uinput`, and Linux
controllers need access to the physical input device. Relay does not install
drivers or change permissions. Local applications may also receive input from
the physical controller.

Android and iOS controllers are described in the
[mobile build guide](../apps/mobile/README.md). Their sessions run in the
foreground and stop when the app is backgrounded.

## Headless Linux

The agent can run without a physical display. The headless command creates
a private X11 display with a terminal. See [the README](../README.md#headless-linux-hosts)
for prerequisites and pairing commands. The private display shares the agent
account's filesystem and process permissions.

The headless command also accepts `--size WIDTHxHEIGHT` for an even-sized
virtual display and `--application /absolute/path` with repeated `--app-arg=…`
arguments for a specific application. Without these options it opens xterm at
1280 × 720. Arguments are passed directly to the application.

Saved display assignments are resolved again when Relay reconnects. If a
display is unavailable or its identity changed, select and save it again in
Displays. Older assignments made with temporary display IDs also need to be
saved again. On X11 the saved identity follows the output connector.

## Daily operation

Optional login startup and tray operation are configured in **Settings**.
See [installation and background operation](INSTALLATION.md) for user and
system services. Screen sharing requires an initial explicit authorization in
the interactive session. Remembered access resumes when Relay launches.

See [troubleshooting](TROUBLESHOOTING.md) for connection and platform issues.

# Relay user guide

## Choose how to view a desktop

Choose **Window** or **Full monitor** on Overview, Devices or the viewer
setup form before connecting. Full monitor is the default. New connections
remember the local preference. Saved sessions reopen in their saved mode.
Disconnect and reconnect with the new selection to change modes.

- **Window** opens a movable, resizable viewer. On Windows, click in the
  viewer to focus it. Keyboard and mouse control requires host permission.
  Changing focus releases held remote keys and buttons. Clicks in the black
  bars are ignored. Use the screen selector in Relay to change remote screens.
- **Full monitor** uses the entire selected display and supports Windows
  edge crossing. On the display map, use arrow keys to select a nearby screen.
  Both modes currently reserve one local display per session.

Linux viewers remain view-only. A nine-digit ID such as `123 456 789` is a
lookup hint. Older 12-character IDs and full fingerprints still work. If two
computers match, specify the host address or use its full fingerprint.

## Set up one-click access

For an already paired computer with a direct address, choose **Overview →
Quick connect → Connect**. An existing viewer session offers **Open Remote
Desktop** instead. Tunnel connections still use the advanced controls.

Trusted computers appear first in **Devices**. When you already have a
trusted computer, select **Add a computer** to open the pairing forms.
If a connection fails, the error stays beside the computer. Choose **Retry**
to reconnect to its current address.

1. On the host, open **Devices → Pairing invitation → Create invitation**.
   Send the single-use invitation privately to the controller. It expires after
   24 hours if unused. The action starts the pairing service when needed.
2. On the controller, paste it into **Pair with an invitation** and select
   **Pair computer**. Discovery supplies the address when available. Otherwise
   enter the host's reachable IP and pairing port, usually 51820.
3. On the host, under **Devices → Trusted controllers**, select
   **Enable unattended access** for this controller and confirm. This grants
   viewing, input, clipboard and file access to the current screens. Relay
   remembers the grant and restores it when Relay launches.
4. On the controller, use **Devices → Connect** for the paired host. Future
   connections need no host clicks while Relay is running. **Saved connections →
   Reconnect** also works. To remove access, select **Disable unattended access**
   or **Revoke** on the host.

On Windows, move the pointer into the assigned physical monitor to control the
remote screen. Use **Ctrl+Alt+Page Down** or **Ctrl+Alt+Page Up** to cycle
through the host's shared screens while controlling. The remote desktop page
also offers a screen selector. **Ctrl+Alt+Shift+F12** releases local input and
ends routing. If monitor hardware changes, enable access again for the new
screen arrangement after revoking the old grant.

For access after a reboot, enable **Settings → Startup and background → Launch
at login** and **Keep running in the tray** on the host. You can also enable
**Start in the tray**. Relay must be running in the logged-in interactive
session for desktop access.

The short Relay ID is displayed in **Devices → Host this computer**. It can
identify a discovered host or be entered with its reachable IP and pairing port.
The full certificate fingerprint is still verified. Pairing by ID requires
comparing the code on both computers once. Invitations avoid simultaneous
approval. The short ID cannot locate a host across the internet on its own.

For direct access over a VPN or another routed network, add the host's reachable
IP and pairing port. The pairing port and the subsequent UDP desktop ports must
be reachable under the network's existing policy. Relay does not change firewall
rules. The separate self-hosted internet tunnel uses the advanced connection flow.

The original six-digit comparison flow remains available through **Pair**.
The advanced Remote Desktop page can also configure individual displays and
permissions manually.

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

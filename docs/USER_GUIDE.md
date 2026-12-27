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
   display, and enable **Allow repeat connections** if desired. Set the
   permissions and start sharing. The controller can connect later while
   Relay is running. Stop sharing to revoke this availability.
4. On the controller, select the paired host in **Remote Desktop** and connect
   to the displayed port, usually 51821. A host with repeat connections enabled
   automatically waits for the next connection from that same controller.

The original six-digit comparison flow remains available through **Pair**.
For headless hosts, `relay-agent pair invite` creates an invitation using the
agent's data directory. Use `relay-agent pair revoke-invite` to invalidate it.
Keep the invitation private. Anyone holding it can pair one controller before
it expires. Pairing alone grants no management permissions.

The host and controller must both enable each optional permission. Input,
clipboard, files and system audio can reveal or change private information.
On Windows, Ctrl+Alt+Shift+F12 restores local input and ends routing.
Linux controllers can view sessions without input suppression.

## Manage a host

Use **System Monitor** to select a paired device. The host must grant each
management permission locally in **Devices**. A terminal runs as the host's
agent account and can execute arbitrary commands. Power actions and process
termination have separate grants and confirmation controls.

Use **Files** during an authorized file session to browse explicitly shared
libraries or send selected files. Received files go to Relay Inbox. Clipboard
sync is opt-in and has no history. Copied files require an additional grant
and local paste approval on the receiver.

## Headless Linux

The agent can run without a physical display. The headless command creates
a private X11 display with a terminal. See [the README](../README.md#headless-linux-hosts)
for prerequisites and pairing commands. The private display shares the agent
account's filesystem and process permissions.

## Daily operation

Optional login startup and tray operation are configured in **Settings**.
See [installation and background operation](INSTALLATION.md) for user and
system services. Screen sharing must be explicitly started in the interactive
session after login.

See [troubleshooting](TROUBLESHOOTING.md) for connection and platform issues.

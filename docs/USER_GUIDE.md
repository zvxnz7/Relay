# Relay user guide

## Pair two computers

1. On the host, open **Devices** and start the pairing service. Note its
   reachable IP address and listen port. The default pairing port is 51820.
2. On the controller, open **Devices**. Select the host or add its address
   and port. Choose **Pair**.
3. Compare the six-digit codes through a trusted channel. Confirm on the
   controller and approve on the host only when the codes match.
4. Open **Remote Desktop** on both computers. Choose the paired peer and
   the displays. Start sharing on the host, then connect from the controller.
   The desktop port defaults to the pairing port plus one.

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

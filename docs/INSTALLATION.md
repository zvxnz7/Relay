# Installation and background operation

Relay supports Windows and Linux desktops. Startup and service registration are
opt-in. Installing a package does not enable a service or change firewall rules.
The desktop application and the agent keep separate identities. Pair each
identity you intend to use.

## Desktop

Build the Windows NSIS package with `npm run tauri build -- --bundles nsis`.
On Ubuntu, build the desktop Debian package with
`npm run tauri build -- --bundles deb`. The current Ubuntu package targets
24.04 amd64. See [PLATFORMS.md](PLATFORMS.md) for runtime requirements.
Desktop installers include FFmpeg. The Windows installer includes the offline
WebView2 installer for machines that lack that runtime. Update signatures and
Windows code signing are separate.

Development builds can prepare the same media runtime with
`node scripts/prepare-media.mjs`. Desktop builds prepare it automatically.
See [third-party media](THIRD_PARTY_MEDIA.md) for source and license information.

In **Settings**, enable **Launch at login** for the current desktop user.
Enable **Keep running in the tray** to hide the window when it is closed.
**Start in the tray** applies only to a login launch and requires both options.
Open Relay from the tray or launch it again. The tray menu can stop hosting or
quit Relay. Quitting ends the listener for that run. **Stop pairing service**
keeps it off across launches until you start it again. Disable or revoke
unattended access separately to stop already authorized screen sharing.

While Relay runs it listens for pairing requests on the saved address or,
by default, UDP 51820 on all IPv4 interfaces. The app retries failed core
tasks with bounded backoff. Remembered screen access requires an initial
explicit selection in the interactive desktop session. A hidden window keeps
the application process running. A process crash requires a new application
launch unless an OS-managed agent is configured separately.

For isolated deployments and testing, set `RELAY_DATA_DIR` to an absolute
base directory before launching. Relay creates separate controller and agent
subdirectories. Set `RELAY_DISABLE_GLOBAL_SHORTCUTS=1` to avoid registering
desktop shortcuts in an isolated test session. This disables emergency shortcut
registration too, so leave it unset during normal desktop use.

## Linux agent

Build the agent with `cargo build --locked --release -p relay-agent --features desktop`.
Package it with
`sh scripts/package-agent-deb.sh target/release/relay-agent target/release/bundle/deb`.
The package provides two disabled systemd units.

The user unit runs the regular agent with the current user's permissions.
Enable it only if you want an independent agent at user login. The user unit
does not start a screen-sharing session. Do not run it alongside the desktop
host on the same address.

```sh
systemctl --user daemon-reload
systemctl --user enable --now relay-agent.service
systemctl --user status relay-agent.service
```

The system unit runs a restricted monitoring agent before graphical login.
It uses a dedicated `relay-agent` account and a private state directory.
The package includes a sysusers definition in
`/usr/share/doc/relay-agent/relay-agent.sysusers`. An administrator must review
the unit and explicitly create the account and enable the service.

```sh
sudo systemd-sysusers /usr/share/doc/relay-agent/relay-agent.sysusers
sudo systemctl daemon-reload
sudo systemctl enable --now relay-agent.service
sudo systemctl status relay-agent.service
```

The system service permits only locally granted read-only metrics. It cannot
open a desktop, shell, power action or process-control operation. Pair using
the service account and its state directory after comparing the codes.

```sh
sudo -u relay-agent relay-agent --data-dir /var/lib/relay-agent pair list
sudo -u relay-agent relay-agent --data-dir /var/lib/relay-agent pair approve REQUEST_ID
sudo -u relay-agent relay-agent --data-dir /var/lib/relay-agent management grant FINGERPRINT --metrics
```

The user and system units use the same default port. Select one or override
the bind address in a systemd drop-in. A user service starts at login by
default. Enabling lingering is a separate administrator decision. Stop and
disable the selected unit with `systemctl --user disable --now` or
`sudo systemctl disable --now` as appropriate before removing its package.
State and trust data are retained for explicit review and removal.

## Windows agent

Build the agent and run the packaging script when a package is needed.

```powershell
cargo build --locked --release -p relay-agent --features desktop
./scripts/package-agent-nsis.ps1 -AgentBinary target/release/relay-agent.exe -OutputDirectory target/release/bundle/nsis
```

The agent-only installer requires administrator approval and installs into
Program Files. It does not register or start a service. The standalone agent
package still requires an accessible FFmpeg executable for desktop sharing.

Audio encoding uses bundled libopus, which requires CMake and a C compiler
when building. Linux audio capture and playback require a PulseAudio-compatible
server and the `pactl`, `parec` and `paplay` utilities.

The `service` command implements a restricted Windows Service Control Manager
host. An administrator may register it with a dedicated low-privilege
account and configure recovery in the Services console. Provision a private
absolute data directory writable only by that account and SYSTEM, and keep
the executable in an administrator-controlled directory. Set the account
before starting the service. The command line must include
`--data-dir ABSOLUTE_DIRECTORY service`. Service mode exposes only locally
granted read-only metrics and never captures or controls the Session 0
desktop. Pair and grant metrics using the same account and data directory.
The interactive desktop host runs in the logged-in user session.

Remove the service registration before upgrading or uninstalling the
agent-only package. The installer checks for the `RelayAgent` service.
Uninstallation leaves identity and trust data intact.

## Troubleshooting

Check the host status in Devices, the selected bind address and the relevant
service status. Linux service logs are available through
`journalctl --user -u relay-agent.service` or
`sudo journalctl -u relay-agent.service`. Windows service startup failures
are recorded in `service-errors.log` in the protected data directory when
that directory is writable. Verify that only one process owns the selected
port. Network reachability and firewall policy remain the administrator's
responsibility. Relay never changes firewall settings.

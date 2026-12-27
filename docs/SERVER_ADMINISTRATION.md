# Server administration

Relay uses the existing paired, encrypted management connection. No Docker,
systemd, or Windows service ports are exposed. A paired controller needs
separate host-local server administration grants.

## Capabilities

The System Monitor page opens a device-specific dashboard for the selected
host. It lists Docker containers and their CPU/memory usage, images, volumes,
configured Compose projects, Linux system services and timers, Windows services
and scheduled tasks, and configured command shortcuts. It provides supported
start, stop, restart, startup and removal actions with confirmation. Container
terminals use the existing bounded native terminal stream and require both
terminal and administration control grants. They run /bin/sh in the container.

Linux service logs use journalctl and container logs use docker logs. Command
output and logs are bounded to 64 KiB, commands time out after 20 seconds, and
lists show at most 256 entries. Docker usage is sampled on request. The
controller stores device group assignments, up to 120 CPU/memory samples per
device, and a CPU alert threshold locally. Monitoring runs every 30 seconds
while the dashboard is open and enabled. Alerts are displayed in that dashboard.
Shared folders continue to use the Files page's existing read-only library grants.

## Authorization and headless hosts

On the host, use Permissions on this computer to grant Server administration
read access or Server administration control to a paired controller. Metrics
permission is also needed for dashboard monitoring. Docker control can be
equivalent to administrator or root access. Terminal access and command
shortcuts can execute code as the host account or in a container. Grant these
capabilities only to trusted controllers. Logs may contain secrets.

A headless agent can run without the desktop feature:

    cargo build -p relay-agent --no-default-features
    relay-agent --data-dir /absolute/agent-data run
    relay-agent --data-dir /absolute/agent-data management grant CONTROLLER_FINGERPRINT --admin-read --admin-control --metrics

Pair and approve the controller first. Grant commands replace the complete
existing grant set, so include any other permissions you intend to retain.
For container terminals add --terminal. Use the same data directory for the
running agent and local management commands. The restricted service mode
remains metrics-only. Relay does not request elevation, sudo, or a password.
Docker socket, systemd, Windows service and Task Scheduler permissions are
enforced by the host operating system. Failures are returned to the controller.

## Host configuration

Optionally create server-administration.json inside the agent data directory.
Only the local host can configure projects and shortcuts. Protect the file and
directory with the same permissions as the agent identity. Example for Linux

    {
      "projects": [{"name": "home", "directory": "/srv/home-compose"}],
      "shortcuts": [{"name": "disk-usage", "program": "/usr/bin/df", "args": ["-h"]}]
    }

Project directories must be absolute and contain the Compose configuration.
Only configured projects can be managed. Start runs compose up -d and remove
runs compose down without requesting volume removal. Shortcut programs must
have absolute paths. Arguments come from the host configuration and are
passed directly to the process without a shell. On Windows use properly escaped
absolute paths. Do not configure untrusted scripts or writable executables.

## Validation and limits

The host needs the relevant native tools on its PATH. Docker and the Compose
plugin must be installed and accessible to the host account. Linux systemd
and journalctl must be available; Windows service and task operations use
PowerShell and schtasks. The Windows service enable/disable actions set startup
to Automatic/Disabled. Linux service and timer actions use systemctl with
non-interactive authorization. Unsupported actions return an error.

The restricted boot service cannot administer the machine. Run the normal
unprivileged agent under an appropriate user account for headless
administration. No service is installed or elevated automatically. Linux
headless operation does not require a graphical desktop. Docker, systemd and
Windows service mutations should be validated on dedicated test hosts with
explicitly approved resources before everyday use. Physical deployment and
permission behavior depend on the host.

### Verification performed

Windows read-only service enumeration passed on the development machine.
Rust administration and protocol tests, Clippy, frontend checks and the
production frontend build passed. An isolated Tauri development launch reached
the running desktop executable. The development console reported a React
script-tag warning.

The Docker CLI was present, but the Docker Desktop daemon was unavailable.
Docker and Compose operations, Linux systemd behavior, and changes to real
Windows services or scheduled tasks remain unverified. No privileged
operations or service mutations were performed.

# Server administration

Open **Administration** to group paired devices and configure their dashboards.
Monitoring is off by default. When enabled, Relay samples CPU, memory and disk
usage while the controller application is running. It retains up to 120
samples per device and 100 alerts locally. CPU and memory threshold crossings
and monitoring failures appear in Recent alerts. Operating-system sleep or
webview throttling can delay samples.

Open **System Monitor → Remote host** to manage a paired computer. The host
must explicitly grant **Server inventories and logs** or **Server control and
container terminals** in its permissions. Grant both to browse and control.
Metrics, terminal access and other capabilities have separate grants. Container
terminals require both server control and shell access. These grants
can be revoked on the host. A Docker daemon can confer extensive control of
the host, and scheduled tasks run under their configured accounts. Grant
access only to trusted controllers.

Choose a resource and load it to view live data. Docker exposes container
state, available CPU and memory usage, recent logs, images, volumes and
Compose projects. Container terminals use the host's Docker CLI and
`/bin/sh` inside the selected container. Compose actions resolve the project
configuration on the host. Projects with missing or multiple configuration
files must be managed locally. Compose down removes containers and networks.

Linux service management uses systemd and the journal. Scheduled tasks lists
systemd timers and can run the service activated by a selected timer. Windows uses the
Service Control Manager and Task Scheduler. Service start, stop, restart and
startup changes, and scheduled task runs, require confirmation in Relay.
Commands run with the existing host account's permissions. Relay does not
elevate privileges or install services. Tool availability and operating-system
policy can limit the results.

Create terminal shortcuts in Administration. In an authorized terminal,
select a shortcut, review its command and confirm before sending it. Shortcuts
are stored locally in plain text. Avoid including passwords, tokens or other
secrets. Commands cannot contain control characters.

For host-controlled shortcuts and Compose projects, create
`server-administration.json` in the host agent data directory. For example,
on Linux

```json
{
  "projects": [{ "name": "home", "directory": "/srv/home-compose" }],
  "shortcuts": [
    { "name": "disk-usage", "program": "/usr/bin/df", "args": ["-h"] }
  ]
}
```

Use absolute paths and protect this file like the agent identity. Shortcuts
run the configured executable and arguments directly without a shell. Only
the host can configure them. A controller needs server control access and
must confirm each run. Configured projects can be started even when no
containers are running. Windows paths must use JSON escaping.

The same management endpoint works for a headless Linux agent. The host must
be paired, locally grant the required permissions and have the relevant
utilities installed. For a headless host, use the same data directory for
the running agent and the local policy command. Pair first, then run
`relay-agent --data-dir /absolute/agent-data management grant CONTROLLER_FINGERPRINT --admin-read --admin-control --metrics`.
Grant commands replace the full grant set, so include other permissions to
retain them. Add `--terminal` for container terminals. An interactive container terminal needs a running
container with a shell. See [the user guide](USER_GUIDE.md) for pairing.

## Validation

Windows read-only service and scheduled-task inventory smoke tests passed.
Linux isolated desktop and headless builds and tests passed, including timer
inventory parsing and input validation. The Linux desktop agent ran 50 tests
with 5 ignored, and the headless agent ran 24 tests. Actual Docker, Compose,
systemd, Windows service and scheduled-task mutations require an authorized
live host and remain unverified.

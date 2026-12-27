#!/bin/sh
# Launch the packaged desktop on an authenticated private Xvfb display.
set -eu

binary=${RELAY_DESKTOP_BIN:-/usr/bin/relay}
[ -x "$binary" ] || { echo "Desktop executable not found: $binary" >&2; exit 1; }
for tool in "${XVFB_BIN:-Xvfb}" xauth xdotool openssl dbus-run-session setsid python3; do
    command -v "$tool" >/dev/null || { echo "Missing test prerequisite: $tool" >&2; exit 1; }
done

scratch=$(mktemp -d "${TMPDIR:-/tmp}/relay-desktop-test.XXXXXXXX")
server= app=
cleanup() {
    [ -z "$app" ] || kill -TERM "-$app" 2>/dev/null || :
    [ -z "$server" ] || kill "$server" 2>/dev/null || :
    [ -z "$app" ] || wait "$app" 2>/dev/null || :
    [ -z "$server" ] || wait "$server" 2>/dev/null || :
    rm -rf -- "$scratch"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
chmod 700 "$scratch"
export HOME="$scratch/home" XDG_CONFIG_HOME="$scratch/config" XDG_DATA_HOME="$scratch/data"
export XDG_CACHE_HOME="$scratch/cache" XDG_RUNTIME_DIR="$scratch/runtime" GDK_BACKEND=x11
export WEBKIT_FORCE_SANDBOX=1 LIBGL_ALWAYS_SOFTWARE=1 GSETTINGS_BACKEND=memory
export DBUS_SYSTEM_BUS_ADDRESS="unix:path=$scratch/no-system-bus"
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
export XAUTHORITY="$scratch/authority"
touch "$XAUTHORITY"
cookie=$(openssl rand -hex 16)
xauth -f "$XAUTHORITY" add :0 . "$cookie"
"${XVFB_BIN:-Xvfb}" -displayfd 3 -screen 0 1600x1000x24 -nolisten tcp -auth "$XAUTHORITY" \
    3>"$scratch/display" >"$scratch/xvfb.log" 2>&1 &
server=$!
for attempt in $(seq 1 100); do
    kill -0 "$server" 2>/dev/null || { cat "$scratch/xvfb.log" >&2; exit 1; }
    [ ! -s "$scratch/display" ] || break
    sleep .1
done
number=$(cat "$scratch/display")
case "$number" in ''|*[!0-9]*) echo 'Invalid private display' >&2; exit 1;; esac
export DISPLAY=":$number"
xauth -f "$XAUTHORITY" add "$DISPLAY" . "$cookie"
setsid dbus-run-session -- "$binary" >"$scratch/app.log" 2>&1 &
app=$!

# Inspect only descendants of this test's session. A window alone can appear
# before WebKit has successfully launched its web process.
has_web_process() {
    python3 - "$app" <<'PY'
import os, sys
root = int(sys.argv[1])
parents, names = {}, {}
for pid in os.listdir('/proc'):
    if not pid.isdigit():
        continue
    try:
        with open('/proc/' + pid + '/stat') as stat:
            fields = stat.read().rsplit(')', 1)[1].split()
        with open('/proc/' + pid + '/cmdline', 'rb') as cmd:
            name = os.path.basename(cmd.read().split(b'\0', 1)[0].decode(errors='replace'))
        parents[int(pid)], names[int(pid)] = int(fields[1]), name
    except (OSError, ValueError, IndexError):
        pass
descendants = {root}
for _ in range(len(parents)):
    additions = {pid for pid, parent in parents.items() if parent in descendants} - descendants
    if not additions:
        break
    descendants.update(additions)
sys.exit(0 if any(names.get(pid) == 'WebKitWebProcess' for pid in descendants) else 1)
PY
}

ready=
for attempt in $(seq 1 150); do
    kill -0 "$app" 2>/dev/null || break
    window=$(xdotool search --onlyvisible --name '^Relay$' 2>/dev/null | head -1 || :)
    if [ -n "$window" ] && has_web_process; then
        sleep 2
        if kill -0 "$app" 2>/dev/null && has_web_process; then ready=yes; break; fi
    fi
    sleep .2
done
if [ "$ready" != yes ]; then
    echo 'Relay and its WebKit web process did not remain open on the private display.' >&2
    cat "$scratch/app.log" "$scratch/xvfb.log" >&2
    exit 1
fi
echo 'Packaged Relay window and WebKit web process remained open on private Xvfb.'

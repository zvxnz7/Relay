#!/bin/sh
# Run the opt-in native clipboard test on a private X server only.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
xvfb=${XVFB_BIN:-Xvfb}
command -v "$xvfb" >/dev/null
command -v xauth >/dev/null
command -v openssl >/dev/null
command -v timeout >/dev/null
cargo test --locked --manifest-path "$root/Cargo.toml" -p relay-clipboard --lib --no-run

scratch=$(mktemp -d "${TMPDIR:-/tmp}/relay-clipboard-x11.XXXXXXXX")
server_pid=
cleanup() {
    if [ -n "$server_pid" ]; then
        kill "$server_pid" 2>/dev/null || :
        wait "$server_pid" 2>/dev/null || :
    fi
    rm -rf -- "$scratch"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
chmod 700 "$scratch"
export XAUTHORITY="$scratch/authority"
unset WAYLAND_DISPLAY WAYLAND_SOCKET

# The server selects and reports its own free display after it starts.
cookie=$(openssl rand -hex 16)
touch "$XAUTHORITY"
xauth -f "$XAUTHORITY" add :0 . "$cookie"
"$xvfb" -displayfd 3 -screen 0 1280x720x24 -nolisten tcp -auth "$XAUTHORITY" \
    3>"$scratch/display" >"$scratch/server.log" 2>&1 &
server_pid=$!
ready=false
for attempt in $(seq 1 50); do
    if ! kill -0 "$server_pid" 2>/dev/null; then
        cat "$scratch/server.log" >&2
        exit 1
    fi
    if [ -s "$scratch/display" ]; then
        ready=true
        break
    fi
    sleep 0.1
done
if [ "$ready" != true ]; then
    cat "$scratch/server.log" >&2
    echo "Private X11 server did not start" >&2
    exit 1
fi
number=$(cat "$scratch/display")
case "$number" in
    ''|*[!0-9]*) echo "Invalid private display number" >&2; exit 1 ;;
esac
display=":$number"
xauth -f "$XAUTHORITY" add "$display" . "$cookie"
export DISPLAY="$display" RELAY_PRIVATE_CLIPBOARD_TEST=1
timeout 90 cargo test --locked --manifest-path "$root/Cargo.toml" -p relay-clipboard --lib \
    native::tests::isolated_x11 -- --ignored --test-threads=1 --nocapture

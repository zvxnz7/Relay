#!/bin/sh
# Exercise native paste confirmation only on a private X server.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
xvfb=${XVFB_BIN:-Xvfb}
for tool in "$xvfb" xauth openssl xdotool zenity cargo timeout; do
    command -v "$tool" >/dev/null
done
# Compile before the short-lived dialog test starts, including on a clean build.
cargo test --locked --manifest-path "$root/Cargo.toml" -p relay-agent \
    --features desktop --lib --no-run
scratch=$(mktemp -d "${TMPDIR:-/tmp}/relay-paste-x11.XXXXXXXX")
server=
test_pid=
cleanup() {
    [ -z "$test_pid" ] || kill "$test_pid" 2>/dev/null || :
    [ -z "$server" ] || kill "$server" 2>/dev/null || :
    [ -z "$test_pid" ] || wait "$test_pid" 2>/dev/null || :
    [ -z "$server" ] || wait "$server" 2>/dev/null || :
    rm -rf -- "$scratch"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
chmod 700 "$scratch"
export XAUTHORITY="$scratch/authority"
unset WAYLAND_DISPLAY WAYLAND_SOCKET
export GDK_BACKEND=x11
cookie=$(openssl rand -hex 16)
touch "$XAUTHORITY"
xauth -f "$XAUTHORITY" add :0 . "$cookie"
"$xvfb" -displayfd 3 -screen 0 1280x720x24 -nolisten tcp -auth "$XAUTHORITY" \
    3>"$scratch/display" >"$scratch/server.log" 2>&1 &
server=$!
for attempt in $(seq 1 50); do
    kill -0 "$server" 2>/dev/null || { cat "$scratch/server.log" >&2; exit 1; }
    [ ! -s "$scratch/display" ] || break
    sleep 0.1
done
number=$(cat "$scratch/display")
case "$number" in ''|*[!0-9]*) echo 'Invalid private display' >&2; exit 1 ;; esac
export DISPLAY=":$number" RELAY_PRIVATE_PASTE_TEST=1
xauth -f "$XAUTHORITY" add "$DISPLAY" . "$cookie"
for answer in no yes; do
    export RELAY_PRIVATE_PASTE_EXPECT="$answer"
    timeout 30 cargo test --locked --manifest-path "$root/Cargo.toml" -p relay-agent \
        --features desktop --lib desktop::clipboard_approval::tests::isolated_x11_confirmation \
        -- --ignored --exact --nocapture >"$scratch/test.log" 2>&1 &
    test_pid=$!
    window=
    for attempt in $(seq 1 200); do
        kill -0 "$test_pid" 2>/dev/null || break
        window=$(xdotool search --onlyvisible --name '^Relay clipboard files$' 2>/dev/null | head -n 1 || :)
        [ -z "$window" ] || break
        sleep 0.1
    done
    [ -n "$window" ] || { cat "$scratch/test.log" >&2; echo 'Private dialog not found' >&2; exit 1; }
    xdotool windowfocus --sync "$window"
    if [ "$answer" = yes ]; then
        xdotool key Tab Return
    else
        xdotool key Escape
    fi
    wait "$test_pid" || { cat "$scratch/test.log" >&2; exit 1; }
    test_pid=
    cat "$scratch/test.log"
done

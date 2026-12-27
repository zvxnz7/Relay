#!/bin/sh
# Validate ext-only clipboard access in a private virtual KWin session.
set -eu

if [ "${1:-}" = --inside ]; then
    binary=$2
    scratch=$3
    kwin=${KWIN_WAYLAND_BIN:-kwin_wayland}
    "$kwin" --virtual --width 1280 --height 720 --socket relay-test \
        >"$scratch/kwin.log" 2>&1 &
    compositor=$!
    trap 'kill "$compositor" 2>/dev/null || :; wait "$compositor" 2>/dev/null || :' EXIT
    trap 'exit 1' HUP INT TERM
    for attempt in $(seq 1 150); do
        kill -0 "$compositor" 2>/dev/null || { cat "$scratch/kwin.log" >&2; exit 1; }
        [ ! -S "$XDG_RUNTIME_DIR/relay-test" ] || break
        sleep 0.1
    done
    [ -S "$XDG_RUNTIME_DIR/relay-test" ] || { cat "$scratch/kwin.log" >&2; exit 1; }
    export WAYLAND_DISPLAY=relay-test RELAY_PRIVATE_CLIPBOARD_TEST=1
    timeout 90 "$binary" wayland_monitor::tests::ext_only_registry --ignored --exact
    timeout 90 "$binary" native::tests::isolated_wayland --ignored --test-threads=1 --nocapture || {
        cat "$scratch/kwin.log" >&2; exit 1;
    }
    exit 0
fi

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
for tool in "${KWIN_WAYLAND_BIN:-kwin_wayland}" dbus-run-session timeout; do
    command -v "$tool" >/dev/null
done
scratch=$(mktemp -d "${TMPDIR:-/tmp}/relay-clipboard-kwin.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
trap 'exit 1' HUP INT TERM
chmod 700 "$scratch"
if [ -n "${RELAY_CLIPBOARD_TEST_BIN:-}" ]; then
    binary=$RELAY_CLIPBOARD_TEST_BIN
else
    command -v python3 >/dev/null
    cargo test --locked --manifest-path "$root/Cargo.toml" -p relay-clipboard --lib \
        --no-run --message-format=json >"$scratch/build.json"
    binary=$(python3 - "$scratch/build.json" <<'PY'
import json, sys
with open(sys.argv[1]) as stream:
    for line in stream:
        item = json.loads(line)
        if item.get("reason") == "compiler-artifact" and item.get("target", {}).get("name") == "relay_clipboard" and item.get("executable"):
            print(item["executable"])
PY
)
fi
[ -x "$binary" ]
mkdir -m 700 "$scratch/runtime" "$scratch/home" "$scratch/config" "$scratch/cache"
export XDG_RUNTIME_DIR="$scratch/runtime" HOME="$scratch/home" XDG_CONFIG_HOME="$scratch/config" XDG_CACHE_HOME="$scratch/cache"
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software KWIN_COMPOSE=Q
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS
dbus-run-session -- sh "$0" --inside "$binary" "$scratch"

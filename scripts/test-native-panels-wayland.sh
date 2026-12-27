#!/bin/sh
# Exercise native GTK drops on a private headless Sway compositor.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
sway=${SWAY_BIN:-sway}
swaymsg=${SWAYMSG_BIN:-swaymsg}
for tool in "$sway" "$swaymsg" dbus-run-session python3 timeout; do
    command -v "$tool" >/dev/null
done
scratch=$(mktemp -d "${TMPDIR:-/tmp}/relay-panels-wayland.XXXXXXXX")
server=
app=
pointer=
cleanup() {
    if [ -n "${SWAYSOCK:-}" ] && [ -n "$server" ]; then
        "$swaymsg" -s "$SWAYSOCK" '[title="^Relay native panels$"] kill' >/dev/null 2>&1 || :
    fi
    [ -z "$app" ] || kill "$app" 2>/dev/null || :
    [ -z "$pointer" ] || kill "$pointer" 2>/dev/null || :
    [ -z "$server" ] || kill "$server" 2>/dev/null || :
    [ -z "$app" ] || wait "$app" 2>/dev/null || :
    [ -z "$pointer" ] || wait "$pointer" 2>/dev/null || :
    [ -z "$server" ] || wait "$server" 2>/dev/null || :
    rm -rf -- "$scratch"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
chmod 700 "$scratch"
if [ -n "${RELAY_PANELS_BIN:-}" ]; then
    binary=$RELAY_PANELS_BIN
else
    cargo build --locked --manifest-path "$root/Cargo.toml" -p relay-files \
        --features native-drag-demo --example native-panels --message-format=json >"$scratch/build.json"
    binary=$(python3 - "$scratch/build.json" <<'PY'
import json, sys
with open(sys.argv[1]) as stream:
    for line in stream:
        item = json.loads(line)
        if item.get("reason") == "compiler-artifact" and item.get("target", {}).get("name") == "native-panels" and item.get("executable"):
            print(item["executable"])
PY
)
fi
[ -x "$binary" ]
if [ -n "${RELAY_POINTER_BIN:-}" ]; then
    pointer_bin=$RELAY_POINTER_BIN
else
    cargo build --locked --manifest-path "$root/Cargo.toml" -p relay-files \
        --features wayland-pointer-test --example wayland-test-pointer --message-format=json >"$scratch/pointer-build.json"
    pointer_bin=$(python3 - "$scratch/pointer-build.json" <<'PY'
import json, sys
with open(sys.argv[1]) as stream:
    for line in stream:
        item = json.loads(line)
        if item.get("reason") == "compiler-artifact" and item.get("target", {}).get("name") == "wayland-test-pointer" and item.get("executable"):
            print(item["executable"])
PY
)
fi
[ -x "$pointer_bin" ]
mkdir -m 700 "$scratch/runtime" "$scratch/home" "$scratch/data"
: >"$scratch/runtime/relay-private-test"
export XDG_RUNTIME_DIR="$scratch/runtime" HOME="$scratch/home" XDG_CONFIG_HOME="$scratch/config"
export GDK_BACKEND=wayland
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK DBUS_SESSION_BUS_ADDRESS
cat >"$scratch/sway.conf" <<'EOF'
xwayland disable
output * mode 1280x720
seat seat0 fallback true
for_window [title="^Relay native panels$"] floating enable
EOF
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=1 \
    WLR_LIBINPUT_NO_DEVICES=1 "$sway" -c "$scratch/sway.conf" >"$scratch/sway.log" 2>&1 &
server=$!
socket=
for attempt in $(seq 1 100); do
    kill -0 "$server" 2>/dev/null || { cat "$scratch/sway.log" >&2; exit 1; }
    for candidate in "$XDG_RUNTIME_DIR"/wayland-*; do
        [ ! -S "$candidate" ] || { socket=$candidate; break; }
    done
    [ -z "$socket" ] || break
    sleep 0.1
done
[ -n "$socket" ] || { cat "$scratch/sway.log" >&2; exit 1; }
export WAYLAND_DISPLAY="${socket##*/}"
for candidate in "$XDG_RUNTIME_DIR"/sway-ipc.*.sock; do
    [ ! -S "$candidate" ] || { SWAYSOCK=$candidate; export SWAYSOCK; break; }
done
[ -n "${SWAYSOCK:-}" ] || { cat "$scratch/sway.log" >&2; exit 1; }
export RELAY_PRIVATE_WAYLAND_TEST=1
mkfifo "$scratch/pointer-input"
exec 3<>"$scratch/pointer-input"
"$pointer_bin" <&3 >"$scratch/pointer.log" 2>&1 &
pointer=$!
for attempt in $(seq 1 100); do
    kill -0 "$pointer" 2>/dev/null || { cat "$scratch/pointer.log" >&2; exit 1; }
    grep -q '^ready$' "$scratch/pointer.log" && break
    sleep 0.1
done
grep -q '^ready$' "$scratch/pointer.log" || { cat "$scratch/pointer.log" >&2; exit 1; }
TMPDIR="$scratch/data" timeout 90 dbus-run-session -- "$binary" --confirm-drag >"$scratch/app.log" 2>&1 &
app=$!
geometry() {
    "$swaymsg" -s "$SWAYSOCK" -t get_tree -r | python3 -c '
import json, sys
title = sys.argv[1]
def find(node):
    if node.get("name") == title:
        r, w = node["rect"], node["window_rect"]
        return r["x"] + w["x"], r["y"] + w["y"], w["width"], w["height"]
    for child in node.get("nodes", []) + node.get("floating_nodes", []):
        result = find(child)
        if result: return result
result = find(json.load(sys.stdin))
if result: print(*result)
' "$1"
}
wait_window() {
    for attempt in $(seq 1 100); do
        kill -0 "$app" 2>/dev/null || { cat "$scratch/app.log" >&2; return 1; }
        result=$(geometry "$1")
        [ -z "$result" ] || { echo "$result"; return 0; }
        sleep 0.1
    done
    "$swaymsg" -s "$SWAYSOCK" -t get_tree -r | python3 -c '
import json, sys
def show(node):
    if node.get("app_id") or node.get("name") == "Relay copy confirmation":
        print(node.get("name"), node.get("app_id"), node.get("rect"), node.get("window_rect"), file=sys.stderr)
    for child in node.get("nodes", []) + node.get("floating_nodes", []): show(child)
show(json.load(sys.stdin))
'
    return 1
}
cursor() {
    printf '%s\n' "$*" >&3
    sleep 0.1
}
window=$(wait_window 'Relay native panels') || { cat "$scratch/app.log" >&2; exit 1; }
set -- $window
[ "$#" -eq 4 ] && [ "$3" -gt 0 ] && [ "$4" -gt 0 ]
x=$1 y=$2 width=$3 height=$4
cursor move "$((x + width / 6))" "$((y + height * 2 / 3))"
cursor down
sleep 0.3
cursor move "$((x + width / 3))" "$((y + height * 2 / 3))"
sleep 0.2
cursor move "$((x + width / 2))" "$((y + height * 2 / 3))"
sleep 0.2
cursor up
dialog=$(wait_window 'Relay copy confirmation') || { cat "$scratch/app.log" >&2; exit 1; }
set -- $dialog
[ "$#" -eq 4 ] && [ "$3" -gt 0 ] && [ "$4" -gt 0 ]
cursor move "$(( $1 + $3 - 50 ))" "$(( $2 + $4 - 30 ))"
cursor down
cursor up
for attempt in $(seq 1 100); do
    grep -q 'Panel copy completed' "$scratch/app.log" && break
    sleep 0.1
done
grep -q 'Panel copy completed' "$scratch/app.log" || { cat "$scratch/app.log" >&2; exit 1; }
source=$(find "$scratch/data" -path '*/Local/Local sample.txt' -type f)
copy=$(find "$scratch/data" -path '*/Remote A/Local sample.txt' -type f)
[ -n "$source" ] && [ -n "$copy" ]
cmp "$source" "$copy"
echo 'Private Wayland native panel drag, confirmation and verified copy passed.'

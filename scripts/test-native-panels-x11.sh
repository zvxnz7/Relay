#!/bin/sh
# Exercise native GTK drag and drop only on a private Xvfb display.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
for tool in "${XVFB_BIN:-Xvfb}" xauth xdotool openssl python3 timeout; do
    command -v "$tool" >/dev/null
done
scratch=$(mktemp -d "${TMPDIR:-/tmp}/relay-panels-test.XXXXXXXX")
server=
app=
cleanup() {
    [ -z "$app" ] || kill "$app" 2>/dev/null || :
    [ -z "$server" ] || kill "$server" 2>/dev/null || :
    [ -z "$app" ] || wait "$app" 2>/dev/null || :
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
export XAUTHORITY="$scratch/authority"
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
cookie=$(openssl rand -hex 16)
touch "$XAUTHORITY"
xauth -f "$XAUTHORITY" add :0 . "$cookie"
"${XVFB_BIN:-Xvfb}" -displayfd 3 -screen 0 1280x720x24 -nolisten tcp -auth "$XAUTHORITY" \
    3>"$scratch/display" >"$scratch/xvfb.log" 2>&1 &
server=$!
for attempt in $(seq 1 100); do
    kill -0 "$server" 2>/dev/null || { cat "$scratch/xvfb.log" >&2; exit 1; }
    [ ! -s "$scratch/display" ] || break
    sleep 0.1
done
number=$(cat "$scratch/display")
case "$number" in ''|*[!0-9]*) echo 'Invalid private display' >&2; exit 1 ;; esac
export DISPLAY=":$number"
xauth -f "$XAUTHORITY" add "$DISPLAY" . "$cookie"
mkdir "$scratch/data"
TMPDIR="$scratch/data" "$binary" --confirm-drag >"$scratch/app.log" 2>&1 &
app=$!
find_window() {
    for attempt in $(seq 1 100); do
        kill -0 "$app" 2>/dev/null || { cat "$scratch/app.log" >&2; return 1; }
        result=$(xdotool search --onlyvisible --name "$1" 2>/dev/null | head -1 || :)
        [ -z "$result" ] || { echo "$result"; return 0; }
        sleep 0.1
    done
    return 1
}
window=$(find_window '^Relay native panels$') || { cat "$scratch/app.log" >&2; exit 1; }
geometry=$(xdotool getwindowgeometry --shell "$window")
width=$(printf '%s\n' "$geometry" | sed -n 's/^WIDTH=//p')
height=$(printf '%s\n' "$geometry" | sed -n 's/^HEIGHT=//p')
y=$((height * 2 / 3))
xdotool mousemove --window "$window" "$((width / 6))" "$y" mousedown 1
sleep 0.3
xdotool mousemove --window "$window" "$((width / 3))" "$y"
sleep 0.2
xdotool mousemove --window "$window" "$((width / 2))" "$y"
sleep 0.2
xdotool mouseup 1
dialog=$(find_window '^Relay copy confirmation$') || { cat "$scratch/app.log" >&2; exit 1; }
xdotool windowfocus "$dialog" key alt+y
for attempt in $(seq 1 100); do
    grep -q 'Panel copy completed' "$scratch/app.log" && break
    sleep 0.1
done
grep -q 'Panel copy completed' "$scratch/app.log" || { cat "$scratch/app.log" >&2; exit 1; }
source=$(find "$scratch/data" -path '*/Local/Local sample.txt' -type f)
copy=$(find "$scratch/data" -path '*/Remote A/Local sample.txt' -type f)
[ -n "$source" ] && [ -n "$copy" ]
cmp "$source" "$copy"
xdotool windowfocus "$window" key ctrl+q
wait "$app"
app=
echo 'Private X11 native panel drag, confirmation and verified copy passed.'

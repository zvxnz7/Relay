#!/bin/sh
# Run the clipboard tests against a private, software-rendered Sway session.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
sway=${SWAY_BIN:-sway}
command -v "$sway" >/dev/null
command -v timeout >/dev/null
cargo test --locked --manifest-path "$root/Cargo.toml" -p relay-clipboard --lib --no-run
scratch=$(mktemp -d "${TMPDIR:-/tmp}/relay-clipboard-wayland.XXXXXXXX")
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
export XDG_RUNTIME_DIR="$scratch" XDG_CONFIG_HOME="$scratch/config"
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK
cat >"$scratch/sway.conf" <<'EOF'
xwayland disable
output * mode 1280x720
seat seat0 fallback true
EOF
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=1 \
    WLR_LIBINPUT_NO_DEVICES=1 "$sway" -c "$scratch/sway.conf" >"$scratch/sway.log" 2>&1 &
server_pid=$!
socket=
for attempt in $(seq 1 100); do
    if ! kill -0 "$server_pid" 2>/dev/null; then
        cat "$scratch/sway.log" >&2
        exit 1
    fi
    for candidate in "$scratch"/wayland-*; do
        if [ -S "$candidate" ]; then
            socket=$candidate
            break
        fi
    done
    [ -n "$socket" ] && break
    sleep 0.1
done
if [ -z "$socket" ]; then
    cat "$scratch/sway.log" >&2
    echo "Private Wayland compositor did not start" >&2
    exit 1
fi
export WAYLAND_DISPLAY="${socket##*/}" RELAY_PRIVATE_CLIPBOARD_TEST=1
timeout 90 cargo test --locked --manifest-path "$root/Cargo.toml" -p relay-clipboard --lib \
    native::tests::isolated_wayland -- --ignored --test-threads=1 --nocapture || {
    cat "$scratch/sway.log" >&2
    exit 1
}

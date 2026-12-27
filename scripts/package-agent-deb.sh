#!/bin/sh
# Build a native Ubuntu/Debian package from a desktop-enabled relay-agent.
set -eu
export LC_ALL=C

if [ "$#" -ne 2 ]; then
    echo "Usage: sh scripts/package-agent-deb.sh /path/to/relay-agent OUTPUT_DIRECTORY" >&2
    exit 2
fi

binary=$(realpath "$1")
if [ ! -x "$binary" ]; then
    echo "Agent binary is not executable: $binary" >&2
    exit 1
fi
if ! "$binary" headless --help >/dev/null 2>&1; then
    echo "Build the agent with the desktop feature before packaging" >&2
    exit 1
fi
for tool in dpkg dpkg-deb dpkg-shlibdeps; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "Missing packaging tool: $tool" >&2
        exit 1
    fi
done
version=$("$binary" --version | awk '{print $2}')
case "$version" in
    ""|[!0-9]*|*[!0-9A-Za-z.+~-]*)
        echo "Invalid agent version: $version" >&2
        exit 1
        ;;
esac
arch=$(dpkg --print-architecture)
mkdir -p "$2"
output=$(cd "$2" && pwd)
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
trap 'exit 1' HUP INT TERM
pkg="$stage/debian/relay-agent"
mkdir -p "$pkg/DEBIAN" "$pkg/usr/bin" "$pkg/usr/share/doc/relay-agent" \
    "$pkg/usr/lib/systemd/user" "$pkg/usr/lib/systemd/system"
script_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
install -m 0644 "$script_root/packaging/systemd/relay-agent-user.service" \
    "$pkg/usr/lib/systemd/user/relay-agent.service"
install -m 0644 "$script_root/packaging/systemd/relay-agent.service" \
    "$pkg/usr/lib/systemd/system/relay-agent.service"
install -m 0644 "$script_root/packaging/systemd/relay-agent.sysusers" \
    "$pkg/usr/share/doc/relay-agent/relay-agent.sysusers"
cat > "$stage/debian/control" <<'EOF'
Source: relay-agent
Section: net
Priority: optional
Maintainer: Relay contributors <relay@example.invalid>
Standards-Version: 4.6.2

Package: relay-agent
Architecture: any
Description: Relay foreground agent
EOF
install -m 0755 "$binary" "$pkg/usr/bin/relay-agent"
dependencies=$(cd "$stage" && dpkg-shlibdeps -O -e"$pkg/usr/bin/relay-agent" | sed -n 's/^shlibs:Depends=//p')
if [ -z "$dependencies" ]; then
    echo "Could not determine shared-library dependencies" >&2
    exit 1
fi
cat > "$pkg/usr/share/doc/relay-agent/README" <<'EOF'
Relay agent

Run relay-agent --help for foreground pairing and management commands.
For a private terminal on a screenless host, run relay-agent headless --help.
Pair and approve the controller on the host before enabling remote access.
The package provides disabled systemd user and restricted system units.
See the Relay installation documentation before enabling either unit.
The package does not enable services or change firewall rules.
EOF
cat > "$pkg/DEBIAN/control" <<EOF
Package: relay-agent
Version: $version
Architecture: $arch
Maintainer: Relay contributors <relay@example.invalid>
Section: net
Priority: optional
Depends: $dependencies, ffmpeg, xvfb, xauth, xterm
Recommends: pulseaudio-utils
Description: Relay foreground remote desktop agent
 Secure pairing, desktop sharing and a private terminal for headless hosts.
EOF
dpkg-deb --build --root-owner-group "$pkg" "$output/relay-agent_${version}_${arch}.deb"

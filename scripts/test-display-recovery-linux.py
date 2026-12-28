"""Exercise desktop resize recovery using a disposable, unprivileged Xvfb.

Requires Cargo, Xvfb, xvfb-run, xauth, xrandr and FFmpeg. The test starts two
authenticated desktop sessions on loopback with input and sharing disabled.
It changes only the private Xvfb mode and removes its temporary home afterward.
"""

import json
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import tempfile


def build_test(root):
    result = subprocess.run(
        ["cargo", "test", "--locked", "-p", "relay-agent", "--features", "desktop",
         "--lib", "--no-run", "--message-format=json"],
        cwd=root, stdout=subprocess.PIPE, text=True, check=True,
    )
    for line in result.stdout.splitlines():
        artifact = json.loads(line)
        if (artifact.get("reason") == "compiler-artifact"
                and artifact.get("target", {}).get("name") == "relay_agent"
                and artifact.get("profile", {}).get("test")
                and artifact.get("executable")):
            return artifact["executable"]
    raise RuntimeError("Cargo did not produce the relay-agent test executable")


def main():
    if sys.platform != "linux" or os.geteuid() == 0:
        raise SystemExit("Run this test as an unprivileged Linux user.")
    for tool in ("cargo", "Xvfb", "xvfb-run", "xauth", "xrandr"):
        if not shutil.which(tool):
            raise SystemExit(f"Required tool is missing: {tool}")
    if not shutil.which(os.environ.get("RELAY_FFMPEG", "ffmpeg")):
        raise SystemExit("FFmpeg is required.")

    root = pathlib.Path(__file__).resolve().parents[1]
    executable = build_test(root)
    with tempfile.TemporaryDirectory(prefix="relay-display-recovery-") as directory:
        temporary = pathlib.Path(directory)
        home = temporary / "home"
        home.mkdir()
        runtime = temporary / "runtime"
        runtime.mkdir(mode=0o700)
        authority = temporary / "Xauthority"
        env = dict(os.environ, HOME=str(home), SHELL="/bin/sh",
                   XDG_CONFIG_HOME=str(temporary / "config"),
                   XDG_CACHE_HOME=str(temporary / "cache"),
                   XDG_DATA_HOME=str(temporary / "data"),
                   XDG_RUNTIME_DIR=str(runtime), RELAY_TEST_PRIVATE_XVFB="1",
                   RELAY_TEST_XAUTHORITY=str(authority))
        for key in ("DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET",
                    "DBUS_SESSION_BUS_ADDRESS", "SSH_AUTH_SOCK", "XDG_SESSION_TYPE"):
            env.pop(key, None)
        command = [
            "xvfb-run", "-a", "-n", "280", "-f", str(authority), "-s",
            "-screen 0 1280x720x24 -nolisten tcp -noreset -fp built-ins",
            executable, "--ignored", "--nocapture", "--exact",
            "desktop::layout_test::isolated_layout_recovery", "--test-threads=1",
        ]
        process = subprocess.Popen(command, cwd=root, env=env, start_new_session=True)
        try:
            return process.wait(timeout=180)
        finally:
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGTERM)
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait()


if __name__ == "__main__":
    raise SystemExit(main())

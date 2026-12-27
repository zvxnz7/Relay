"""Run an opt-in, loopback-only headless desktop integration test on Linux.

Requires Cargo, Xvfb, xauth, xterm, xclip and FFmpeg. Run as an unprivileged user.
The test uses temporary homes and private X displays. It compares pairing
codes, persists trust, and exchanges input, a file and clipboard text.
Pass --one-use to test the legacy flow. Pass --custom-display to exercise
an explicitly sized display and application launch.
"""

import json
import ctypes
import os
import pathlib
import queue
import re
import signal
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time


def build_artifact(root, args, name, test=False):
    result = subprocess.run(
        ["cargo", *args, "--locked", "-p", "relay-agent", "--features", "desktop",
         "--message-format=json"], cwd=root, stdout=subprocess.PIPE, text=True, check=True
    )
    for line in result.stdout.splitlines():
        artifact = json.loads(line)
        if (artifact.get("reason") == "compiler-artifact"
                and artifact.get("target", {}).get("name") == name
                and artifact.get("profile", {}).get("test") == test
                and artifact.get("executable")):
            return artifact["executable"]
    raise RuntimeError(f"Cargo did not produce the {name} executable")


def stream_lines(process):
    result = queue.Queue()
    def consume():
        for line in process.stdout:
            print(line.rstrip(), flush=True)
            result.put(line)
        result.put(None)
    threading.Thread(target=consume, daemon=True).start()
    return result


def wait_for(lines, pattern, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        try:
            line = lines.get(timeout=max(0.01, end - time.monotonic()))
        except queue.Empty:
            break
        if line is None:
            raise RuntimeError(f"Process exited before reporting {pattern}")
        match = re.search(pattern, line)
        if match:
            return match
    raise RuntimeError(f"Timed out waiting for {pattern}")


def descendants(pid):
    path = pathlib.Path(f"/proc/{pid}/task/{pid}/children")
    try:
        children = [int(x) for x in path.read_text().split()]
    except FileNotFoundError:
        return []
    return children + [desc for child in children for desc in descendants(child)]


def terminal_env(pid, base):
    for child in descendants(pid):
        try:
            if pathlib.Path(f"/proc/{child}/comm").read_text().strip() != "xterm":
                continue
            data = pathlib.Path(f"/proc/{child}/environ").read_bytes().split(b"\0")
            env = dict(base)
            for entry in data:
                key, sep, value = entry.partition(b"=")
                if sep and key in (b"DISPLAY", b"XAUTHORITY"):
                    env[key.decode()] = value.decode()
            if "DISPLAY" in env and "XAUTHORITY" in env:
                return env
        except FileNotFoundError:
            pass
    raise RuntimeError("Private xterm environment not found")


def stop(process):
    if process and process.poll() is None:
        os.killpg(process.pid, signal.SIGINT)
        try:
            process.wait(timeout=4)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()


def pointer_position():
    x11 = ctypes.CDLL("libX11.so.6")
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
    x11.XDefaultRootWindow.restype = ctypes.c_ulong
    x11.XQueryPointer.argtypes = [
        ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_ulong),
        ctypes.POINTER(ctypes.c_ulong), *([ctypes.POINTER(ctypes.c_int)] * 4),
        ctypes.POINTER(ctypes.c_uint),
    ]
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
    display = x11.XOpenDisplay(None)
    if not display:
        raise RuntimeError("Cannot open the private X display")
    try:
        root, child = ctypes.c_ulong(), ctypes.c_ulong()
        x, y, local_x, local_y = (ctypes.c_int() for _ in range(4))
        mask = ctypes.c_uint()
        if not x11.XQueryPointer(display, x11.XDefaultRootWindow(display),
                                 ctypes.byref(root), ctypes.byref(child), ctypes.byref(x),
                                 ctypes.byref(y), ctypes.byref(local_x), ctypes.byref(local_y),
                                 ctypes.byref(mask)):
            raise RuntimeError("Cannot query the private X pointer")
        return x.value, y.value
    finally:
        x11.XCloseDisplay(display)


if sys.argv[1:] == ["--pointer-position"]:
    print(*pointer_position())
    raise SystemExit(0)

if sys.platform != "linux":
    raise SystemExit("This test requires Linux.")
if os.geteuid() == 0:
    raise SystemExit("Run this test as an unprivileged user.")
if any(arg not in ("--one-use", "--custom-display") for arg in sys.argv[1:]):
    raise SystemExit("Usage: test-headless-linux.py [--one-use] [--custom-display]")
paired = "--one-use" not in sys.argv[1:]
custom_display = "--custom-display" in sys.argv[1:]
width, height = (1600, 900) if custom_display else (1280, 720)

workspace = pathlib.Path(__file__).resolve().parents[1]
agent = build_artifact(workspace, ["build"], "relay-agent")
harness = build_artifact(workspace, ["test", "--lib", "--no-run"], "relay_agent", test=True)
for _ in range(100):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as desktop, \
            socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as pairing:
        desktop.bind(("127.0.0.1", 0))
        port = desktop.getsockname()[1]
        if port < 2:
            continue
        try:
            pairing.bind(("127.0.0.1", port - 1))
        except OSError:
            continue
        address = f"127.0.0.1:{port}"
        pairing_address = f"127.0.0.1:{port - 1}"
        break
else:
    raise RuntimeError("Could not reserve adjacent loopback ports")

with tempfile.TemporaryDirectory(prefix="relay-headless-e2e-") as temporary:
    root = pathlib.Path(temporary)
    home = root / "home"
    home.mkdir()
    env = dict(os.environ, HOME=str(home), SHELL="/bin/sh", XDG_CONFIG_HOME=str(root / "config"),
               XDG_CACHE_HOME=str(root / "cache"), XDG_DATA_HOME=str(root / "data"))
    for key in ("DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET",
                "DBUS_SESSION_BUS_ADDRESS", "SSH_AUTH_SOCK"):
        env.pop(key, None)
    common = dict(stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                  text=True, bufsize=1, start_new_session=True)
    host = client = clip = None
    try:
        host_args = [agent, "--bind", address, "headless"]
        if not paired:
            host_args.append("--one-use")
        if custom_display:
            xterm = shutil.which("xterm")
            if not xterm:
                raise RuntimeError("xterm is required for the custom display test")
            host_args.extend(["--size", f"{width}x{height}", "--application", xterm,
                              "--app-arg=-title", "--app-arg=Relay-test"])
        host = subprocess.Popen([*host_args, "--control", "--clipboard", "--files"],
                                env=env, **common)
        host_lines = stream_lines(host)
        if paired:
            host_key = wait_for(host_lines, r"Pairing service \S+ · fingerprint ([a-f0-9]{64})").group(1)
        else:
            host_key = wait_for(host_lines, r"One-use fingerprint ([a-f0-9]{64})").group(1)
        client_env = dict(env, RELAY_TEST_XVFB_HOST=address)
        if paired:
            client_env.update(RELAY_TEST_PAIRED="1", RELAY_TEST_PAIRING_ADDR=pairing_address,
                              RELAY_TEST_CONTROLLER_DIR=str(root / "controller"),
                              RELAY_TEST_HOST_ID=host_key)
        client = subprocess.Popen(["xvfb-run", "-a", "-n", "191", "-s",
                                   "-screen 0 1280x720x24 -nolisten tcp -noreset -fp built-ins",
                                   harness, "--ignored", "--nocapture", "--exact",
                                   "desktop::lan_test::isolated_host"], env=client_env, **common)
        client_lines = stream_lines(client)
        if paired:
            code = wait_for(client_lines, r"Controller pairing code (\d{6})").group(1)
            deadline = time.monotonic() + 10
            while True:
                listing = subprocess.run([agent, "pair", "list"], env=env, capture_output=True,
                                         text=True, check=True).stdout
                match = re.search(r"^([a-f0-9]{8}-[a-f0-9]{32})\s+.+?\s+(\d{6})\s+\d+s\s+AwaitingApproval",
                                  listing, re.MULTILINE)
                if match:
                    break
                if time.monotonic() >= deadline:
                    raise RuntimeError("No pending host pairing request")
                time.sleep(0.1)
            if match.group(2) != code:
                raise RuntimeError("Pairing codes differ")
            subprocess.run([agent, "pair", "approve", match.group(1)], env=env, check=True)
            client.stdin.write("match\n")
            client.stdin.flush()
        client_key = wait_for(client_lines, r"Test controller ([a-f0-9]{64})").group(1)
        host.stdin.write(client_key + "\n")
        host.stdin.flush()
        # A local controller can connect before the CLI's status poll sees
        # the listening phase.
        wait_for(host_lines, r"Waiting for the approved controller|Authenticated · waiting for video|Sharing · H\.264")
        if not paired:
            client.stdin.write(host_key + "\n")
            client.stdin.flush()
        wait_for(client_lines, r"File verified", 40)
        xenv = terminal_env(host.pid, env)
        for _ in range(20):
            position = subprocess.run([sys.executable, __file__, "--pointer-position"],
                                      env=xenv, capture_output=True, text=True, check=True, timeout=2)
            x, y = map(int, position.stdout.split())
            if abs(x - width / 4) <= 2 and abs(y - height / 4) <= 2:
                break
            time.sleep(0.1)
        else:
            raise RuntimeError(f"Remote pointer did not move to the requested position: {x}, {y}")
        for _ in range(20):
            read = subprocess.run(["xclip", "-selection", "clipboard", "-out"],
                                  env=xenv, capture_output=True, timeout=2)
            if read.stdout == b"relay-xvfb-check":
                break
            time.sleep(0.1)
        else:
            raise RuntimeError("Incoming clipboard text was not applied")
        clip = subprocess.Popen(["xclip", "-selection", "clipboard", "-in", "-quiet"],
                                env=xenv, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL, start_new_session=True)
        clip.stdin.write(b"relay-xvfb-response")
        clip.stdin.close()
        wait_for(client_lines, r"Clipboard response verified", 15)
        if client.wait(timeout=10) != 0:
            raise RuntimeError("Client test failed")
        # The inbox also contains Relay's private resume checkpoint directory.
        files = [path for path in (home / "Relay Inbox").iterdir() if path.is_file()]
        assert len(files) == 1 and files[0].read_bytes() == bytes([42]) * 500000
        print("HEADLESS E2E PASS: video, pointer movement, clipboard round trip and file verified")
    finally:
        stop(clip)
        stop(client)
        stop(host)

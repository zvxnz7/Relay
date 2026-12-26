# Relay input

Standalone Windows and Linux input engine for Relay. The crate provides native
input adapters, physical monitor routing and session safety. It has no network
transport, authentication, pairing, application state or rendering code.

## Architecture

| Component          | Responsibility                                                                                                                          |
| ------------------ | --------------------------------------------------------------------------------------------------------------------------------------- |
| `event`            | Physical USB HID keyboard usages, button transitions, repeats, normalized and relative motion, wheel units and monotonic event metadata |
| `geometry`         | Physical-pixel monitor layout, assignments, coordinate conversion and validation                                                        |
| `routing`          | Pure routing state, entry hysteresis, held-input tracking, emergency release and disconnection handling                                 |
| `platform`         | Explicitly started native capture and injection adapters                                                                                |
| `injection`        | Input validation, held-input recovery, rate limiting, bounded worker and lease watchdog                                                 |
| `relay-input-demo` | Standalone inspection, mapping, simulation, timing and opt-in native tests                                                              |

The crate uses `relay-media` for `Display`, `DisplayId`, `Rect`, `Size` and
`enumerate_displays`. Geometry is expressed in physical desktop pixels.
Negative origins, differently sized monitors and vertical arrangements are
supported. Logical UI coordinates must be converted at the UI boundary.
Mirrored or overlapping monitors are rejected because a pointer cannot
independently select them. A layout replacement disarms routing until the host
starts a new session.

For a windowed remote view, call `Router::restrict_to_region` before starting
native capture. The region must lie inside the assigned physical monitor.
Leaving the region releases the remote target. Stop capture and rebuild the
router when the window or video geometry changes. The [renderer](../relay-render/README.md)
provides `ViewInputRouter::set_viewport` to calculate the visible video region
and map pointer positions through scaling and cropping.

## Build and test

Rust 1.88 or newer is required. The crate uses the root Cargo workspace and lockfile. Build from the repository root with these commands.

```text
cargo fmt --manifest-path crates/relay-input/Cargo.toml -- --check
cargo check --locked --manifest-path crates/relay-input/Cargo.toml --all-targets
cargo clippy --locked --manifest-path crates/relay-input/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path crates/relay-input/Cargo.toml
cargo build --release --locked --manifest-path crates/relay-input/Cargo.toml
```

Set `CARGO_BUILD_JOBS=4` when sharing the machine with other builds. No
administrator privileges, driver installation or system configuration changes
are required for the implemented backends.

## Demonstration

Use the following prefix in place of `<demo>`.

```text
cargo run --release --locked --manifest-path crates/relay-input/Cargo.toml --bin relay-input-demo --
```

| Command                                         | Behavior                                                                                              |
| ----------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| `<demo> list`                                   | List native monitor IDs, bounds and available refresh rates                                           |
| `<demo> capabilities`                           | Probe available desktop APIs and show limitations                                                     |
| `<demo> simulate`                               | Show synthetic routing transitions and emergency release                                              |
| `<demo> map assignments.json -1200 100`         | Map a physical desktop point without capturing or injecting input                                     |
| `<demo> bench 100000`                           | Measure synthetic routing and validation throughput                                                   |
| `<demo> observe assignments.json 3`             | Start passive global capture for three seconds and print routing transitions                          |
| `<demo> suppress assignments.json 3 --activate` | Explicitly enable Windows suppression for three seconds after a two-second warning                    |
| `<demo> window-test --activate`                 | Open a dedicated 15-second test window and send F24 only after Enter is pressed in the focused window |

Capture commands require a duration from one to ten seconds. The suppression
demo sends no input to any remote device. Its emergency shortcut is
Ctrl+Alt+Shift+F12. Use it only when you can safely move the pointer between
the selected monitors. Suppression and the test window are disabled by default.
The window test checks focus before injecting and closes automatically. The
Linux test window requires an X11 session.

Create an assignment file using IDs from `list`. This example contains
illustrative IDs that must be replaced with actual authenticated device and
display identifiers.

```json
[
  {
    "local_display_id": "replace-with-local-display-id",
    "target": {
      "device_id": "paired-device-id",
      "display_id": "remote-display-id",
      "size": { "width": 2560, "height": 1440 }
    }
  }
]
```

Re-enumerate display IDs after a restart or topology change. Unassigned
monitors remain local. Several assignments can target different
devices or displays. Movement must cross the configured entry threshold before
the remote target activates. Returning to a local monitor releases the remote
session immediately. Held modifiers are mirrored on entry and released when
physically released. Keys and buttons already pressed locally retain their
local release.

## Public interfaces

`MonitorLayout` validates assignments and exposes physical point lookup.
`normalize` and `denormalize` convert between physical pixels and inclusive
0–65535 coordinates. `Router::handle` accepts `CaptureEvent` and returns
`Routing` with ordered `RouteAction` values. `Router::disconnect`,
`Router::replace_layout` and `Router::stop` return releases that the host must
deliver. The emergency key and modifiers are configurable through
`RoutingConfig`.

The following example exercises routing without native input.

```rust
use relay_input::{
    Assignment, CaptureEvent, Display, DisplayId, MonitorLayout, Point, Rect,
    RemoteTarget, Router, RoutingConfig, Size,
};

fn main() -> relay_input::Result<()> {
    let display = |id: &str, x| Display {
        id: DisplayId(id.into()),
        name: id.into(),
        size: Size { width: 1920, height: 1080 },
        bounds: Rect { x, y: 0, width: 1920, height: 1080 },
        refresh_hz: None,
        adapter: "example".into(),
    };
    let layout = MonitorLayout::new(
        vec![display("local", 0), display("assigned", -1920)],
        vec![Assignment {
            local_display_id: "assigned".into(),
            target: RemoteTarget {
                device_id: "paired-device".into(),
                display_id: "remote-screen".into(),
                size: Size { width: 2560, height: 1440 },
            },
        }],
    )?;
    let mut router = Router::new(layout, RoutingConfig::default(), Point { x: 10, y: 50 })?;
    let entered = router.handle(CaptureEvent::Move(Point { x: -20, y: 50 }));
    assert!(entered.suppress_local);
    let release = router.stop();
    assert!(!release.actions.is_empty());
    Ok(())
}
```

`NativeCapture::start` requires a validated router and `CaptureOptions`.
The default mode is `Observe`. Windows suppression requires
`CaptureMode::RouteAndSuppress` explicitly. Capture produces
`CaptureNotice::Routing` and `CaptureNotice::Ended`. Call `heartbeat` while
the authorized session is alive. On termination, process the release in the
ended notice or the target returned by `stop`. Dropping capture stops its
worker, but cannot deliver a remote release to the host.

The endpoint accepts `InputEvent` through `InjectionSession` or
`ManagedInjection`. The latter runs a bounded worker and autonomously releases
held inputs when its lease expires. The following helper opens the appropriate
native backend after the host has authorized a session.

```rust
use relay_input::{DisplayId, InjectionConfig, ManagedInjection};

fn start_injection(id: &DisplayId) -> relay_input::Result<ManagedInjection> {
    #[cfg(windows)]
    let backend = relay_input::platform::WindowsInjector::open(id)?;
    #[cfg(target_os = "linux")]
    let backend = relay_input::platform::X11Injector::open(id)?;
    ManagedInjection::start(backend, InjectionConfig::default(), 512)
}
```

Submit validated events with `submit`, renew with `heartbeat` only while the
authenticated session is alive, and call `close` on disconnect. A false
submission result means motion was dropped. A full transition queue aborts the
worker and returns an error. The worker releases its tracked keys and buttons
on exit. A direct `InjectionSession` requires the caller to invoke
`check_timeout` or `heartbeat` periodically. Its destructor attempts release.
Native release can fail, so observe errors from `close` and keep the endpoint
watchdog active.

## Native backends and permissions

### Windows

The adapter uses low-level keyboard and mouse hooks on a dedicated message
thread. Hook callbacks use a bounded nonblocking channel and exclude
`LLKHF_INJECTED` and `LLMHF_INJECTED` events. Suppression is opt-in and
limited to active assigned monitors. Raw Input offers asynchronous,
device-specific high-rate input and merits future measurement, but does not
provide the same global suppression behavior. Hooks can be removed by Windows
if callbacks exceed the operating system timeout.

The suppression adapter maintains a virtual pointer while the physical
pointer is anchored. On return it requests a tagged cursor restoration via
SendInput. It does not hide the local cursor or manage fullscreen windows.
Cursor restoration and live suppression require an interactive validation
pass. The capture lease and emergency chord fail open locally when capture
stops. Windows checks monitor geometry periodically and stops on a change.

The injector uses `SendInput` with physical scan codes, extended-key flags,
virtual-desktop absolute coordinates, relative motion, five buttons and both
wheel axes. UIPI restricts injection to processes at equal or lower integrity
levels. Elevated applications, UAC secure desktop, login screens and other
protected desktops may reject input or be inaccessible. SendInput does not
reliably identify UIPI failures. No privilege elevation or security bypass is
attempted. Existing physical keys can affect injected input.

### Linux

The X11 adapter uses XInput 2.1 or later for passive raw events and XTest for
injection. It filters XTest source devices identified when capture starts.
Motion is sampled at up to 250 Hz, with pending motion flushed before
transitions. Xorg evdev keycodes are assumed to equal Linux input codes plus
eight. X11 global suppression is unsupported. Xwayland is rejected by the
shared display enumeration path.

Wayland requires compositor-mediated permission. The RemoteDesktop portal
can authorize injection through EIS and libei. The InputCapture portal can
authorize capture using pointer barriers and EIS. Neither backend is
implemented. Portal consent, compositor support, revocation and zone changes
need explicit handling. `uinput` can create virtual devices but commonly
requires privileged device access and system configuration, so this crate does
not use it. A headless X server can validate X11 protocol behavior, but cannot
validate a physical desktop, Wayland consent or seamless suppression.

### Keyboard layouts

`KeyCode` serializes as a numeric USB HID keyboard usage. The receiver
interprets it as a physical key, so Polish and US layouts are resolved by the
target operating system. Right Alt is distinct and can act as AltGr on Polish
layouts. Windows may synthesize a related Ctrl transition for AltGr. The
engine does not send text or force a keyboard layout. Text entry across
different layouts and international input methods needs a separate,
explicitly designed text-input feature if required.

## Safety and ordering

All capture is explicitly started. No raw key stream or typed content is
persisted. Motion may be coalesced or dropped under pressure. Key and button
transitions are never treated as disposable motion. A full transition queue
ends the session and requests release. The injection session rejects unknown
keys, invalid transitions, excessive movement or scrolling, backwards
sequence numbers and timestamps, and excessive input rates. It releases
tracked inputs on errors and disconnects. The default lease is two seconds.

The emergency shortcut is handled locally before forwarding. The host must
reliably deliver release notifications and the remote endpoint must retain
its independent watchdog. If the process crashes, Windows removes its hooks
and local input resumes. A remote endpoint cannot know immediately that the
controller crashed, so its lease is essential.

Each `Routing` has a capture sequence and monotonic microsecond timestamp.
A routing result may contain several actions. Assign a strictly increasing
`InputEvent.sequence` to each `Send` action for the receiving session, and
retain nondecreasing timestamps. The host must preserve transition order
and ensure releases cannot be overtaken by stale input. Gaps in sequence
numbers are allowed. Never log event contents.

## Integration with Relay

1. Enumerate local displays through `relay-media` and show their physical
   bounds in the future Displays page. Obtain remote display IDs and sizes
   from the authenticated device registry. Do not start capture on selection
   alone.
2. Create assignments and a `MonitorLayout`. Start capture only after the
   user explicitly enables remote control and the target is authenticated.
   Windows can use opt-in suppression. Linux currently supports passive X11
   observation only.
3. Use `Entered` to activate the selected remote display. Request its video
   stream from the existing media engine and render it in the assigned local
   monitor's fullscreen surface. The input crate does not create that surface.
   The media stream's cursor metadata and the normalized input position should
   share the same remote display geometry.
4. Forward `Send` actions over the existing authenticated control channel.
   Begin with reliable ordered delivery for all actions. If the transport later
   supports disposable motion, fence it around transitions and releases and
   reject stale session data at the receiver. This crate defines no wire
   transport or security protocol.
5. On `ReleaseAll`, capture termination, disconnection or topology change,
   reliably release all held inputs at the remote endpoint and close or reset
   its injection session. Handle the release returned by `stop` even during
   application shutdown. On the endpoint use `ManagedInjection` and renew
   its lease only on authenticated liveness.
6. Expose status and errors to Tauri through a small native integration layer.
   Keep hooks and injection workers off the UI thread. Rebuild the layout
   after a monitor change and require an explicit reactivation. Show a clear
   local emergency shortcut and disable unsupported capabilities.

Conventional remote desktop sessions can use the same event types and
injection worker without monitor routing. Mobile controllers can send
normalized positions, relative motion and supported physical key usages once
the host has authenticated them. Mobile text input needs separate design.

## Dependencies and trade-offs

The crate uses `windows-sys` for Windows APIs, `x11rb` for XInput2,
XTest and RandR, `libc` for Linux polling, `crossbeam-channel` for bounded
queues, `smallvec` for routing actions, and `serde` for event serialization.
`relay-media` brings its own platform dependencies. Windows APIs require
no bundled driver. X11 requires an authorized X server with the relevant
extensions. Linux portal dependencies inherited from `relay-media` do not
grant input permissions.

The Windows [SendInput documentation](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput)
describes integrity restrictions. The [low-level hook documentation](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc)
describes timeout behavior and recommends Raw Input for many monitoring uses.
The [XInput specification](https://cgit.freedesktop.org/xorg/proto/inputproto/tree/specs/XI2proto.txt)
and [XTest specification](https://xorg.freedesktop.org/archive/current/doc/xextproto/xtest.pdf)
describe the X11 extensions. The portal
[RemoteDesktop](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.RemoteDesktop.html)
and [InputCapture](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.InputCapture.html)
interfaces describe compositor-mediated access.

## Validation and measurements

Windows 11 compiled the crate and passed formatting, Clippy and 15 automated
tests. A separately enabled 150 ms passive hook test passed. The monitor list
reported 1920×1080 at 240 Hz and 2560×1440 at 144 Hz. No live Windows
suppression or SendInput test was performed, to avoid interfering with the
active desktop. The dedicated window test and short opt-in suppression test
remain available for a controlled manual session.

Ubuntu 24.04 on `zvserver` passed formatting, all-target compilation,
Clippy and 15 automated tests. A separately enabled private Xvfb test
verified XTest key, button and scroll injection and XInput2 feedback filtering.
It used an isolated 1280×720 virtual display. This does not verify physical
Ubuntu input devices, Wayland or desktop permission behavior.

The passive Windows test can be explicitly enabled in PowerShell.

```powershell
$env:RELAY_TEST_OBSERVE = "1"
cargo test --locked --manifest-path crates/relay-input/Cargo.toml --test contracts windows_passive_capture_expires -- --ignored --exact
Remove-Item Env:RELAY_TEST_OBSERVE
```

The X11 smoke test requires a private Xvfb server owned by the test user.
The test rejects display numbers below 100 and checks the server process
before injecting. With `xvfb-run` and `xauth` available, run it on a free
high-numbered display.

```sh
xvfb-run --server-num=177 --server-args="-screen 0 1280x720x24 -nolisten tcp -noreset" \
  env XDG_SESSION_TYPE=x11 RELAY_TEST_X11_INPUT=1 cargo test --locked \
  --manifest-path crates/relay-input/Cargo.toml --test contracts \
  x11_injection_and_feedback_filter_in_private_display -- --ignored --exact --nocapture
```

The Windows release benchmark processed 100,000 synthetic routing events at
10.86 million events/s, with reported p50, p95 and p99 of 100 ns each. Synthetic
injection validation reached 11.40 million events/s. Timer resolution limits
the percentiles and these figures exclude operating system calls and transport.
The Ubuntu Xvfb smoke tests measured 384–417 µs total backend time for six
operations, 10.52–10.54 ms elapsed including polling, and nine filtered events.
These are smoke-test measurements, not sustained native latency benchmarks.

## Remaining validation

Validate Windows live suppression, restoration across mixed-DPI displays,
high-polling-rate mice, hot-plug behavior and SendInput against a focused test
window. Validate X11 on a physical Ubuntu desktop and implement portal and libei
support for Wayland before offering Linux seamless routing. Measure end-to-end
latency, CPU use and event loss with the authenticated transport once available.

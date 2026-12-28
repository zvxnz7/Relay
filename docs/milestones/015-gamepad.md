# Task 015 gamepad forwarding

Gamepad forwarding is an optional desktop session permission, independent of keyboard and mouse control. It defaults off in saved requests. Enable it on both the controller and the sharing computer to forward one compatible gamepad. Only one session may use gamepad forwarding in the desktop app at a time. Other displays can continue to stream without it.

## Platform support

- Windows captures the first connected XInput controller. The host requires an already installed, accessible ViGEmBus driver and uses the ViGEm client to create an Xbox 360 virtual controller. Relay does not install drivers or change system permissions.
- Linux captures the first compatible evdev controller with the required Xbox-style buttons and axes. The host uses /dev/uinput to create a virtual controller. The user must already have access to the relevant /dev/input/event* device and /dev/uinput. Relay does not change permissions.
- The capture is passive. Local applications may also receive the physical controller input. The first compatible controller is selected automatically and can reconnect after removal.
- Buttons, triggers and both sticks are forwarded. Guide, rumble, multiple controllers and non-XInput-compatible Windows devices are not supported. Linux controller mappings vary by driver, so devices outside the supported axis layout may not be detected.

## Session and safety

Version 8 remains the default and has unchanged offer framing. A controller requesting gamepad forwarding sends a version 9 offer with a gamepad consent flag. The host replies with the selected version and its own consent. A version 8 peer cannot negotiate gamepad forwarding. Mismatched or unsupported versions fail closed. Existing pairing identities remain valid.

The host accepts gamepad snapshots only for an authenticated session with both permissions enabled. Keyboard and mouse messages retain their separate permission checks. Snapshots are size limited, reserved button bits are rejected, and updates are rate limited. A single latest snapshot replaces pending updates. The output is neutralized and removed after 750 ms without a fresh snapshot, when the controller disconnects, or when the session ends. Native device creation failures end the session with an error.

## Validation

Automated tests cover offer framing, malformed extensions, authorization, reserved button rejection, rate limiting, and exclusive session selection.

On Windows, the agent and input test suites passed with 56, 13 and 4 contract tests respectively. Seven agent tests and one input contract test were ignored because they require external or interactive resources. Tauri backend tests passed with 23 tests and one interactive test ignored. Strict Clippy passed for the agent and input crates.

On Linux, the input crate passed an all-targets check and both gamepad unit
tests. The integrated desktop agent also passed its all-targets check and
strict Clippy on the isolated Linux test server. The server used a temporary
private CMake installation for the bundled Opus build. No system packages were
installed for the check.

Physical controller capture and virtual-device behavior require a suitable controller and an already configured host, and have not been verified on hardware here. Linux device access and virtual output likewise require a configured host for live validation.

The native interfaces are documented by [Microsoft XInput](https://learn.microsoft.com/en-us/windows/win32/api/xinput/nf-xinput-xinputgetstate), [vigem-client](https://docs.rs/vigem-client/latest/vigem_client/), and [evdev uinput](https://docs.rs/evdev/latest/evdev/uinput/struct.VirtualDevice.html).

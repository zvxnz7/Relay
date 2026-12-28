# Task 015 — Advanced remote desktop

## Implemented

- Desktop protocol version 8 negotiates decoder capabilities and labels each video packet with its codec. H.264 is mandatory. The host selects AV1 or HEVC only after a hardware encoder succeeds in a real FFmpeg probe and the viewer advertises support. Otherwise it uses the existing H.264 path.
- HEVC uses Annex B VPS, SPS and PPS. AV1 uses low-overhead OBUs with temporal delimiters and a bounded sequence header. Software encoders are available for explicit codec diagnostics.
- The receiver rejects unknown codecs, unadvertised or changing codecs, invalid keyframe configuration and oversized packets. Desktop peers must use the same protocol version. Existing pairing identities and trust records remain valid.
- Host profiles offer automatic, low-bandwidth, balanced, high-refresh and Ultra HD targets. The capture loop paces at up to 30, 60 or 120 frames per second. Static frames are repeated at a lower rate to maintain liveness and flush the parsers. Targets scale with the source resolution without upscaling.
- Direct and relay RTT measurements adjust bitrate conservatively. Concurrent hosted displays share a weighted 80 Mbit/s target budget by default. Allocation is revisited every two seconds and unused capacity is redistributed.
- The host profile is available in Remote Desktop and is retained in saved connection requests. Existing saved requests default to automatic.
- Existing multi-display sessions, saved assignments, cursor compositing, physical input routing and file exchange remain in place.
- Saved assignments resolve Windows monitor interface identities or Linux X11 output names against the current display inventory. Missing, ambiguous and legacy runtime identities require a new selection. X11 names identify connectors, and Windows identities may change when a monitor is moved or its driver changes.
- The headless Linux display supports a bounded custom size and an explicitly selected application. An isolated 1600 × 900 Xvfb session passed pairing, video, pointer input, clipboard and file transfer checks.
- The host retains version 8 compatibility and negotiates optional gamepads
  using version 9. Saved display assignments use platform identities, and
  desktop and cursor changes are retained through the capture pacing interval.
  The Windows capture paths hold at most one DXGI acquisition while waiting
  for a slot. Cached CPU pixels are reused only when the protected-content
  state matches the current frame.
- The common X11 BGRA layout reuses the capture reply allocation. Decoded
  frames retain only the latest presentation candidate, while compressed
  packets remain ordered and bounded.
- Fresh X11 images can be composited in place. A pristine image is retained
  during cursor-only intervals and discarded on screen damage.
- Layout changes release input and reconnect with fresh geometry after resolving
  the original display identity. An emergency stop prevents reconnection.

## Validation

Windows validation used an installed FFmpeg executable with libx265 and libaom-av1. Synthetic HEVC and AV1 encode/decode round trips passed with both software and automatic decoder selection. Encrypted QUIC loopback tests passed for H.264, HEVC and AV1. A separate wire test rejects unknown codecs, inconsistent configuration and size limits. Unit tests cover negotiation rejection, AV1 and HEVC framing, profile limits and bandwidth redistribution.

On the Windows test machine, Relay's synthetic H.264 probe initialized NVENC,
AMF and Media Foundation. QSV failed to initialize. Synthetic H.264, HEVC and
AV1 NVENC frames also passed through Relay's encoder and software decoder.
The opt-in tests are in `crates/relay-media/tests/pipeline.rs` and
`crates/relay-media/tests/advanced_codec.rs`. These checks do not capture a
physical screen or establish sustained GPU performance.

Windows workspace tests, strict Clippy, compilation, frontend type checking,
linting, formatting and the production build passed on the integrated branch.
Linux desktop compilation and strict input and agent Clippy passed on the
private test server. See PROGRESS.md for the final combined checks.

A temporary opt-in Linux soak test on commit `6681b53` ran an authenticated
QUIC session for 60.43 seconds on a private 1280 × 720 Xvfb display. A 30 Hz
test painter produced 1,303 received frames and 1,301 decoded frames, with no
six-second stalls. Input, clipboard, files, audio and gamepad were disabled.
The test and its live descendants peaked at 246.2 MiB summed sampled RSS and
used 78.9 CPU seconds. Five-second `/proc` samples can miss peaks and count
shared pages more than once. Xvfb, the painter and sampler were excluded.

A separate four-second software H.264 demo with full-screen 1080p updates
encoded 60.12 fps at a 60 fps target and 71.89 fps at a 120 fps target. The
latter run reported 41 queue drops and 62 skipped ticks. This synthetic result
does not establish sustained high-refresh performance on physical hardware.

The opt-in `python3 scripts/test-display-recovery-linux.py` test starts two
authenticated desktop sessions on loopback inside a private Xvfb. It changes
the virtual screen from 1280 × 720 to 960 × 540 and back, and checks that both
sessions reconnect and video resumes. Five runs passed on Linux. Input,
clipboard, files and audio are disabled. The test verifies the X socket belongs
to the current user's Xvfb with the private authority and TCP disabled before
changing its mode. Physical monitor
disconnection and Windows resolution changes remain unverified.

The private Xvfb cursor regression also moves the virtual pointer and changes
the screen color. It checks that previous cursor positions remain pristine.

## Linux software measurements

On an i5-1240P, three interleaved four-second runs compared the previous X11
capture cache with the updated cache. The test used private Xvfb, a full-screen
color painter, composited cursors and native software H.264 encode/decode.
Median results were as follows.

| Profile  | Frames/s before → after | Source ms before → after | App RSS MiB before → after |
| -------- | ----------------------: | -----------------------: | -------------------------: |
| 1080p60  |           50.83 → 55.74 |            6.860 → 5.214 |                84.9 → 75.6 |
| 1440p60  |           37.93 → 40.14 |            9.520 → 7.495 |              141.1 → 114.4 |
| 4K60     |           14.79 → 15.73 |          25.393 → 23.043 |              247.3 → 217.0 |
| 1080p120 |           68.19 → 75.46 |            5.306 → 3.653 |                85.3 → 77.4 |

These short, sequential measurements exclude network transport and native
presentation. RSS was sampled through `/proc` and can double-count shared
pages. They do not establish sustained production streaming performance.
The host could not access its GPU render device, so VA-API and QSV probes
failed to initialize. No device permissions were changed.

## Limits and follow-up

- Synthetic NVENC HEVC and AV1 encoding passed on the Windows test machine.
  Physical capture, sustained performance and other GPUs remain unverified.
  Check driver support, FFmpeg options and licensing on each target system.
- Real 4K and 120 fps capture, display presentation, thermal behavior and sustained bandwidth have not been measured. The executable pipeline uses CPU BGRA capture and conversion, so its targets depend on hardware and workload. The optional native GPU path is not integrated into foreground streaming.
- The automatic decoder is delegated to FFmpeg. Software fallback and GPU decoding need validation on each supported device.
- Keyboard routing uses physical HID usages by default. A viewer can map letter positions between QWERTY, QWERTZ and AZERTY arrangements. Symbols and number keys follow the host layout. Cursor compositing remains part of the video stream, and the input router governs monitor transitions. Physical cursor timing and keyboard layouts still require platform testing.
- Virtual displays and headless capture require an available display backend. Physical display creation and Linux input suppression remain platform limitations. Monitor identity behavior on physical Windows displays has not been validated.
- X11 output names identify connectors. Replacing a monitor on the same connector
  cannot be distinguished by this identity alone.
- The budget limits encoder targets rather than measuring or policing all network traffic. Streams converge after the next two-second sample, and video bitrate changes restart the encoder at a keyframe.

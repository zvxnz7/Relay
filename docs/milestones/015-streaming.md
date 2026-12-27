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

## Validation

Windows validation used an installed FFmpeg executable with libx265 and libaom-av1. Synthetic HEVC and AV1 encode/decode round trips passed with both software and automatic decoder selection. Encrypted QUIC loopback tests passed for H.264, HEVC and AV1. A separate wire test rejects unknown codecs, inconsistent configuration and size limits. Unit tests cover negotiation rejection, AV1 and HEVC framing, profile limits and bandwidth redistribution.

The Windows media and agent test suites, strict Clippy and the Tauri all-targets compilation check passed, as did frontend type checking, linting, 36 tests and the production frontend build. The repository-wide Prettier check reported an existing formatting issue in TASKS.md. See the integration report for final combined checks.

## Limits and follow-up

- Actual HEVC and AV1 hardware encoding has not been validated on a compatible GPU. Driver support, FFmpeg encoder options and distribution licensing must be checked on each target system. FFmpeg and codec libraries are not bundled by this change.
- Real 4K and 120 fps capture, display presentation, thermal behavior and sustained bandwidth have not been measured. The executable pipeline uses CPU BGRA capture and conversion, so its targets depend on hardware and workload. The optional native GPU path is not integrated into foreground streaming.
- The automatic decoder is delegated to FFmpeg. Software fallback and GPU decoding need validation on each supported device.
- Keyboard routing uses physical HID usages by default. A viewer can map letter positions between QWERTY, QWERTZ and AZERTY arrangements. Symbols and number keys follow the host layout. Cursor compositing remains part of the video stream, and the input router governs monitor transitions. Physical cursor timing and keyboard layouts still require platform testing.
- Virtual displays and headless capture require an available display backend. Physical display creation and Linux input suppression remain platform limitations. Monitor identity behavior on physical Windows displays has not been validated.
- The budget limits encoder targets rather than measuring or policing all network traffic. Streams converge after the next two-second sample, and video bitrate changes restart the encoder at a keyframe.

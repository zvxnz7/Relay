# Task 014 — Mobile controllers

## Implementation

Added native Android and iOS controller applications under `apps/mobile` and a shared Rust controller core. Android uses a JNI bridge, Android Keystore and MediaCodec/AudioTrack. iOS uses a C bridge, Keychain, VideoToolbox and AVAudioEngine. Both include discovery, authenticated pairing, trust management, LAN and opt-in self-hosted Internet routes, a foreground remote desktop, touch and trackpad input, a keyboard and external input handling. The interfaces expose clipboard text/images, file browsing and exchange, system monitoring, power requests and a basic terminal.

The core reuses Relay's identity, trust, QUIC/TLS transport, connectivity, scoped file transfer and clipboard implementations. Clipboard support can now be built without the desktop OS clipboard dependencies. The file crate uses the existing exclusive rename implementation on Android and iOS as well as Linux. The mobile app uses the desktop v8 wire format and advertises H.264 only. The desktop host retains v8 compatibility when supporting newer desktop protocols.

## Security and resource use

Discovery is an untrusted hint. Pairing uses a single-use invitation with a pinned host identity or a code comparison. Subsequent connections pin the stored host identity, and the host authorizes each operation independently. The session periodically checks local trust and stops on revocation. Private identity material is stored using the platform's secure storage. Android encrypts it with a Keystore-held AES key. iOS stores it in the Keychain with a device-only, unlocked accessibility class.

Control, clipboard, files and audio are opt-in. Video, audio and event queues are bounded. The native decoders require hardware H.264 support. Input can be released and the session ended from the desktop view. Sessions stop in the background, with a limited Android system-picker grace period. No public relay is configured by default. Internet tickets and relay tokens are retained only in memory.

The host's adaptive bitrate controller can respond to measured path RTT and relay selection. The mobile client bounds its video queue and waits for a keyframe after overflow. Mobile-specific network adaptation and battery measurements have not been validated on devices.

## Verification

On Windows, using a worktree-local Cargo target directory:

- `cargo fmt -p relay-mobile-core` and `cargo clippy -p relay-mobile-core --all-targets --locked -- -D warnings` passed.
- `cargo test -p relay-mobile-core --locked` passed 2 tests. A real loopback QUIC/TLS test exercises invitation pairing, pinned reconnect, desktop negotiation, synthetic H.264 framing, input, clipboard and trust removal against a test host.
- `cargo test -p relay-files --lib --locked` passed 5 tests.
- `cargo test -p relay-clipboard --no-default-features --lib --locked` passed 7 tests.
- Java source syntax was parsed with the JDK compiler API. This did not type-check against Android APIs.

## Limitations and remaining validation

The available Windows environment has no Android SDK, NDK, Gradle, Xcode or Swift toolchain. Neither native app has been compiled, signed, installed or tested on a phone. Android and iOS Rust cross-compilation, JNI linking, Swift compilation, hardware decoding, audio playback, system clipboard and picker behavior, and live host sessions still need native builds and device testing. Real Windows/Linux host authorization and Internet routes were not validated by the loopback test.

Mobile clients support one file at a time up to 1 GiB. Clipboard file batches and resumable mobile downloads are not implemented. Received files remain in the private inbox until exported. Terminal output is plain text and does not provide a full terminal emulator. Keyboard text entry supports the US HID mapping, with clipboard available for other text. Hardware decoder availability varies by device. No mobile screen capture, inbound control or background agent is provided.

Build and pairing instructions are in `apps/mobile/README.md`. Task acceptance remains subject to native build and physical-device validation.

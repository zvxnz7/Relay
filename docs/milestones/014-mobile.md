# Task 014 — Mobile controllers

## Implementation

Added native Android and iOS controller applications under `apps/mobile` and a shared Rust controller core. Android uses a JNI bridge, Android Keystore and MediaCodec/AudioTrack. iOS uses a C bridge, Keychain, VideoToolbox and AVAudioEngine. Both include discovery, authenticated pairing, trust management, LAN and opt-in self-hosted Internet routes, a foreground remote desktop, touch and trackpad input, a keyboard and external input handling. The interfaces expose clipboard text/images, file browsing and exchange, system monitoring, power requests and a basic terminal.

The core reuses Relay's identity, trust, QUIC/TLS transport, connectivity, scoped file transfer and clipboard implementations. Clipboard support can now be built without the desktop OS clipboard dependencies. The file crate uses the existing exclusive rename implementation on Android and iOS as well as Linux. The mobile app uses the desktop v8 wire format and advertises H.264 only. The desktop host retains v8 compatibility when supporting newer desktop protocols.

## Security and resource use

Discovery is an untrusted hint. Pairing uses a single-use invitation with a pinned host identity or a code comparison. Subsequent connections pin the stored host identity, and the host authorizes each operation independently. The session periodically checks local trust and stops on revocation. Private identity material is stored using the platform's secure storage. Android encrypts it with a Keystore-held AES key. iOS stores it in the Keychain with a device-only, unlocked accessibility class.

Control, clipboard, files and audio are opt-in. Video, audio and event queues are bounded. The native decoders require hardware H.264 support. Input can be released and the session ended from the desktop view. Sessions stop in the background, with a limited Android system-picker grace period. No public relay is configured by default. Internet tickets and relay tokens are retained only in memory.

Native operations carry a session ID so queued input, clipboard requests, file
operations and media reads cannot affect a replacement session. Backgrounding
also cancels pending connections and terminal starts. Staged upload copies are
removed when a transfer is canceled or its queue is dropped.

The host's adaptive bitrate controller can respond to measured path RTT and relay selection. The mobile client bounds its video queue and waits for a keyframe after overflow. Mobile-specific network adaptation and battery measurements have not been validated on devices.

## Verification

On Windows, using a worktree-local Cargo target directory:

- `cargo fmt -p relay-mobile-core` and `cargo clippy -p relay-mobile-core --all-targets --locked -- -D warnings` passed.
- `cargo test -p relay-mobile-core --locked` passed 2 tests. A real loopback QUIC/TLS test exercises invitation pairing, pinned reconnect, desktop negotiation, synthetic H.264 framing, input, clipboard and trust removal against a test host.
- `cargo test -p relay-files --lib --locked` passed 5 tests.
- `cargo test -p relay-clipboard --no-default-features --lib --locked` passed 7 tests.
- Java source syntax was parsed with the JDK compiler API. This did not type-check against Android APIs.

The integrated mobile core also checks host-generated version 8 wire fixtures.
A separate temporary QUIC/TLS harness using the desktop host's actual offer,
control and video framing confirmed version 8 fallback against version 9
capabilities, H.264 delivery, key release and rejection of unauthorized gamepad
messages. Locked dependency graphs resolved for Android and iOS targets.
Android API 29 is the minimum, and the iOS build script selects an explicit SDK
and architecture. These checks do not replace native builds.

Android native compilation passed from an isolated archive of commit
`8cec77d`. Gradle 8.9 ran `buildRelayRust`, `externalNativeBuildDebug` and
`compileDebugJavaWithJavac` against SDK 35, NDK 26.1 and JDK 17. Rust, bundled
Opus and JNI compiled for arm64-v8a and x86_64. The JNI and core libraries
required only system libraries in their ELF dependency lists. No APK was
assembled or installed. Gradle reported SDK XML version warnings.

The integrated mobile lifecycle, session-scoping and upload cleanup changes
also passed Android Rust, JNI and Java compilation on commit `1091e47` for
both ABIs. The subsequent `1fb0b50` change only simplifies Rust cleanup
conditionals to satisfy Clippy.

## Limitations and remaining validation

Android hardware decoding, audio playback, system clipboard and picker
behavior still need device testing. The available Windows and Linux hosts
cannot compile the iOS app, which requires macOS and Xcode. Swift compilation,
iOS linking and signing remain unverified. Neither app has been installed or
tested on a phone. Independent Internet routes remain unverified.

Mobile clients support one file at a time up to 1 GiB. Clipboard file batches and resumable mobile downloads are not implemented. Received files remain in the private inbox until exported. Terminal output is plain text and does not provide a full terminal emulator. Keyboard text entry supports the US HID mapping, with clipboard available for other text. Hardware decoder availability varies by device. No mobile screen capture, inbound control or background agent is provided.

Build and pairing instructions are in `apps/mobile/README.md`. Task acceptance remains subject to native build and physical-device validation.

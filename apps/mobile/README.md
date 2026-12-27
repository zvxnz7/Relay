# Relay mobile controllers

Android and iOS are foreground controllers for Relay hosts. They share the Rust networking, identity, authorization, file and clipboard implementation. The native interfaces use a small C ABI. They cannot capture or control the mobile device.

## Build Android

Install JDK 17, Gradle 8.9, Android SDK 35, an Android NDK and CMake 3.22.1. Make CMake available on PATH for the bundled Opus build. Install the Rust toolchain required by the workspace and the Android targets. Configure the Android SDK and NDK paths for Gradle and cargo-ndk.

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --locked
cd apps/mobile/android
gradle assembleDebug
```

Set `ANDROID_HOME` and `ANDROID_NDK_HOME` to the installed SDK and NDK directories. The Gradle task builds the Rust library for arm64 and x86_64 before packaging the APK. The debug APK is written under `build/outputs/apk/debug/`. Android 10 or later and a hardware H.264 decoder are required. The project does not include a Gradle wrapper or release signing credentials.

## Build iOS

Use a Mac with Xcode 16 or newer, XcodeGen, CMake on PATH, and the workspace Rust toolchain. Install the target for the device or simulator you intend to use.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
cd apps/mobile/ios
sh scripts/build-rust.sh iphoneos
xcodegen generate --spec project.yml
xcodebuild -project RelayMobile.xcodeproj -scheme RelayMobile -sdk iphoneos -configuration Debug build
```

For an Apple Silicon simulator, run `sh scripts/build-rust.sh iphonesimulator arm64` before building with the iphonesimulator SDK. For an Intel simulator, install `x86_64-apple-ios` and pass `x86_64` instead. The script creates the static library consumed by Xcode. Re-run it after Rust changes. Device installation requires an Apple signing team configured in Xcode. VideoToolbox hardware decoding may be unavailable in the simulator, so use a physical device for video validation.

## Pair and connect

1. Start the Relay agent on the Windows or Linux host and enable the desired host permissions. Start desktop sharing when using the remote desktop.
2. On the phone, open Devices. Use a discovered host or enter its reachable IP address and port. Discovery results are unverified until the host identity is authenticated.
3. Pair using a single-use invitation issued by the host, or compare the displayed pairing codes and confirm on both devices. Keep the invitation private.
4. Select the trusted host in Desktop, choose the session permissions, then connect. The host independently authorizes each operation. Use End to stop the session and release input.
5. For a routed network or VPN, enter the reachable host address. For a self-hosted Internet relay, enter the host's current ticket, HTTPS relay URL and optional token. Relay credentials and tickets remain in memory and must be re-entered after an app restart.

Files are exchanged one at a time through the system picker or the host's authorized libraries. Received files stay in the app's private inbox and can be exported through the system picker. Clipboard synchronization is opt-in and limited to text and images. The terminal supports basic text input and output.

Relay disconnects on backgrounding to avoid persistent sessions and power use. Android permits a short grace period for the system file picker. An emergency End control is available in the desktop view. Host-side access can be revoked independently.

## Verification

From the repository root, run `cargo test -p relay-mobile-core --locked` and `cargo clippy -p relay-mobile-core --all-targets --locked -- -D warnings`. The loopback test uses real QUIC/TLS and synthetic video payloads. It does not validate native decoding, audio playback, system clipboard access or a physical mobile device. See `docs/milestones/014-mobile.md` for current verification and limitations.

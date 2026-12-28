# Dependency license review

Review date 2026-12-27. This inventory records package metadata for the locked dependencies. It is not legal advice or a substitute for reviewing the actual notices of distributed binaries.

## Scope

The npm inventory includes the full lockfile, including development and optional platform packages. The tables below retain the original Windows-focused inventory, with the updater version corrected. The integrated target metadata and mobile requirements are recorded in the later review below. External runtime binaries require a separate release review. Workspace packages do not declare a license in their manifests, so distribution terms need a project-owner decision.

## Review findings

Direct npm packages use MIT, Apache-2.0, ISC or OFL-1.1 metadata. The Geist font carries OFL-1.1. Preserve notices for dependencies and fonts shipped in the application. The lockfile contains 548 npm package entries. The integrated Windows metadata counts are recorded below with their scope.

The npm lockfile entries requiring additional license review are

- lightningcss 1.33.0 (MPL-2.0)
- lightningcss-android-arm64 1.33.0 (MPL-2.0)
- lightningcss-darwin-arm64 1.33.0 (MPL-2.0)
- lightningcss-darwin-x64 1.33.0 (MPL-2.0)
- lightningcss-freebsd-x64 1.33.0 (MPL-2.0)
- lightningcss-linux-arm-gnueabihf 1.33.0 (MPL-2.0)
- lightningcss-linux-arm64-gnu 1.33.0 (MPL-2.0)
- lightningcss-linux-arm64-musl 1.33.0 (MPL-2.0)
- lightningcss-linux-x64-gnu 1.33.0 (MPL-2.0)
- lightningcss-linux-x64-musl 1.33.0 (MPL-2.0)
- lightningcss-win32-arm64-msvc 1.33.0 (MPL-2.0)
- lightningcss-win32-x64-msvc 1.33.0 (MPL-2.0)

The Windows Cargo entries requiring additional license review are

- cssparser 0.38.0 (MPL-2.0)
- cssparser-macros 0.7.1 (MPL-2.0)
- dtoa-short 0.3.5 (MPL-2.0)
- option-ext 0.2.0 (MPL-2.0)
- selectors 0.41.0 (MPL-2.0)

MPL-2.0 entries carry file-level obligations. Review the exact files and notices included in the release. FFmpeg licensing depends on the separately supplied build and enabled codecs. Check its configuration, notices and any applicable codec patent obligations before distribution. The optional native FFmpeg feature and Linux package dependencies require their own release review.

## Direct npm dependencies

| Package                     | Locked version | Declared license  |
| --------------------------- | -------------- | ----------------- |
| @eslint/js                  | 10.0.1         | MIT               |
| @fontsource-variable/geist  | 6.0.0          | OFL-1.1           |
| @tailwindcss/vite           | 4.3.5          | MIT               |
| @tauri-apps/api             | 2.13.0         | Apache-2.0 OR MIT |
| @tauri-apps/cli             | 2.13.1         | Apache-2.0 OR MIT |
| @testing-library/jest-dom   | 8.0.0          | MIT               |
| @testing-library/react      | 16.3.3         | MIT               |
| @testing-library/user-event | 14.6.15        | MIT               |
| @types/node                 | 26.6.12        | MIT               |
| @types/react                | 19.3.4         | MIT               |
| @types/react-dom            | 19.3.0         | MIT               |
| @vitejs/plugin-react        | 6.4.0          | MIT               |
| @xterm/addon-fit            | 0.11.0         | MIT               |
| @xterm/xterm                | 6.0.0          | MIT               |
| class-variance-authority    | 0.7.1          | Apache-2.0        |
| clsx                        | 2.1.1          | MIT               |
| cn                          | 0.5.2          | MIT               |
| eslint                      | 10.17.0        | MIT               |
| eslint-plugin-react-hooks   | 7.1.1          | MIT               |
| eslint-plugin-react-refresh | 0.5.8          | MIT               |
| globals                     | 17.15.1        | MIT               |
| jsdom                       | 31.3.0         | MIT               |
| lucide-react                | 1.96.0         | ISC               |
| next-themes                 | 0.4.6          | MIT               |
| prettier                    | 3.10.3         | MIT               |
| radix-ui                    | 1.10.0         | MIT               |
| react                       | 19.3.1         | MIT               |
| react-dom                   | 19.3.1         | MIT               |
| react-router-dom            | 7.18.8         | MIT               |
| shadcn                      | 4.24.1         | MIT               |
| sonner                      | 2.0.8          | MIT               |
| tailwind-merge              | 3.7.3          | MIT               |
| tailwindcss                 | 4.3.5          | MIT               |
| tw-animate-css              | 1.5.0          | MIT               |
| typescript                  | 6.0.3          | Apache-2.0        |
| typescript-eslint           | 8.77.0         | MIT               |
| vite                        | 8.4.6          | MIT               |
| vitest                      | 5.1.2          | MIT               |
| zustand                     | 5.1.1          | MIT               |

## Direct Rust dependencies

Direct dependencies of workspace members in the filtered Windows graph, including build and development dependencies

| Package                      | Locked version | Declared license                                        |
| ---------------------------- | -------------- | ------------------------------------------------------- |
| base64                       | 0.23.1         | MIT OR Apache-2.0                                       |
| bincode                      | 1.3.3          | MIT                                                     |
| blake3                       | 1.8.9          | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception |
| bytes                        | 1.12.2         | MIT                                                     |
| cap-fs-ext                   | 4.0.3          | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT     |
| cap-std                      | 4.0.3          | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT     |
| clap                         | 4.6.10         | MIT OR Apache-2.0                                       |
| clipboard-rs                 | 0.3.6          | MIT                                                     |
| cpal                         | 0.16.0         | Apache-2.0                                              |
| crossbeam-channel            | 0.5.17         | MIT OR Apache-2.0                                       |
| dirs                         | 6.0.0          | MIT OR Apache-2.0                                       |
| drag                         | 2.2.0          | Apache-2.0 OR MIT                                       |
| flate2                       | 1.1.11         | MIT OR Apache-2.0                                       |
| fs2                          | 0.4.3          | MIT/Apache-2.0                                          |
| hkdf                         | 0.12.4         | MIT OR Apache-2.0                                       |
| hostname                     | 0.4.2          | MIT                                                     |
| if-addrs                     | 0.13.4         | MIT OR BSD-3-Clause                                     |
| image                        | 0.25.10        | MIT OR Apache-2.0                                       |
| iroh                         | 1.7.0          | MIT OR Apache-2.0                                       |
| junction                     | 1.4.2          | MIT                                                     |
| mdns-sd                      | 0.13.11        | Apache-2.0 OR MIT                                       |
| notify                       | 8.2.2          | CC0-1.0                                                 |
| nvml-wrapper                 | 0.13.0         | MIT OR Apache-2.0                                       |
| opus                         | 0.4.0          | MIT/Apache-2.0                                          |
| percent-encoding             | 2.3.2          | MIT OR Apache-2.0                                       |
| portable-pty                 | 0.9.0          | MIT                                                     |
| postcard                     | 1.2.0          | MIT OR Apache-2.0                                       |
| quinn                        | 0.11.12        | MIT OR Apache-2.0                                       |
| rand                         | 0.10.5         | MIT OR Apache-2.0                                       |
| rcgen                        | 0.14.12        | MIT OR Apache-2.0                                       |
| rustls                       | 0.23.49        | Apache-2.0 OR ISC OR MIT                                |
| rustls-pki-types             | 1.16.0         | MIT OR Apache-2.0                                       |
| serde                        | 1.0.230        | MIT OR Apache-2.0                                       |
| serde_json                   | 1.0.157        | MIT OR Apache-2.0                                       |
| sha2                         | 0.10.9         | MIT OR Apache-2.0                                       |
| smallvec                     | 1.16.7         | MIT OR Apache-2.0                                       |
| subtle                       | 2.6.1          | BSD-3-Clause                                            |
| sysinfo                      | 0.37.2         | MIT                                                     |
| tauri                        | 2.13.1         | Apache-2.0 OR MIT                                       |
| tauri-build                  | 2.8.1          | Apache-2.0 OR MIT                                       |
| tauri-plugin-autostart       | 2.5.1          | Apache-2.0 OR MIT                                       |
| tauri-plugin-global-shortcut | 2.3.2          | Apache-2.0 OR MIT                                       |
| tauri-plugin-notification    | 2.4.0          | Apache-2.0 OR MIT                                       |
| tauri-plugin-single-instance | 2.4.5          | Apache-2.0 OR MIT                                       |
| tauri-plugin-updater         | 2.14.1         | Apache-2.0 OR MIT                                       |
| tempfile                     | 3.27.0         | MIT OR Apache-2.0                                       |
| thiserror                    | 2.0.24         | MIT OR Apache-2.0                                       |
| tokio                        | 1.55.0         | MIT                                                     |
| tracing                      | 0.1.45         | MIT                                                     |
| tracing-subscriber           | 0.3.24         | MIT                                                     |
| uuid                         | 1.30.0         | Apache-2.0 OR MIT                                       |
| windows                      | 0.62.2         | MIT OR Apache-2.0                                       |
| windows-service              | 0.8.1          | MIT OR Apache-2.0                                       |
| windows-sys                  | 0.61.2         | MIT OR Apache-2.0                                       |
| x509-parser                  | 0.18.1         | MIT OR Apache-2.0                                       |

## Integrated platform metadata and distribution obligations

On 2026-12-27, locked Cargo metadata was generated offline with
`cargo metadata --locked --offline --format-version 1 --filter-platform TARGET`.
The counts below follow normal and build dependency edges from all workspace
members or from `relay-mobile-core`, exclude development edges and count
registry packages once per target. Metadata resolves workspace features and
does not prove a native build or show exactly what a binary ships.

| Target                   | Workspace packages | Mobile core packages |
| ------------------------ | -----------------: | -------------------: |
| x86_64-pc-windows-msvc   |                541 |                  349 |
| x86_64-unknown-linux-gnu |                555 |                  342 |
| aarch64-linux-android    |                480 |                  336 |
| x86_64-linux-android     |                481 |                  337 |
| aarch64-apple-ios        |                484 |                  338 |
| aarch64-apple-ios-sim    |                484 |                  338 |

The npm lock contains 548 package entries. The integrated lock resolves
`tauri-plugin-updater` 2.14.1 and `zip` 9.7.3. The updater previously
pulled the ZIP extraction advisories through version 2.12.0. OSV checks on
2026-12-27 found no in-scope vulnerabilities for Windows, Linux, Android or
iOS using the workspace's all-features target graphs. Bincode 1.3.3 and
Windows Chrono 0.4.46 were reported as unmaintained. A Zbus advisory appeared
in the lockfile but was outside the checked target graphs. Re-run the checks
against the exact release features and lockfile before distribution.

The mobile core directly uses Opus 0.4.0, Bincode 1.3.3 and the existing
Relay identity, transport, file and clipboard crates. Opus resolves
`opusic-sys` 0.7.9 (BSD-3-Clause), which bundles libopus by default and
uses a C compiler and CMake. Preserve the native library's notices as well as
the Rust crate notices. Android requires JDK 17, Gradle 8.9, Android SDK 35,
NDK, CMake and the Rust Android targets. The native app targets arm64 and
x86_64, with Android 10 as its minimum. iOS requires macOS, Xcode 16 or newer,
XcodeGen and the appropriate Rust iOS target. Device signing and store
distribution require separately provisioned credentials. Android JNI native
compilation passed for arm64 and x86_64. iOS native linking, platform
permission behavior and hardware decoders still need validation.

The optional `native-ffmpeg` feature resolves `ffmpeg-sys-next` 9.1.1.
It needs compatible FFmpeg development libraries and headers and the build
toolchain required by its bindings. The foreground pipeline uses an external
FFmpeg executable, with a working H.264 encoder and decoder. HEVC and AV1
depend on the installed build and driver capabilities. Confirm the exact
FFmpeg configuration, codec licenses, patent obligations, GPU driver terms,
and required notices for every distributed artifact. The desktop packages do
not bundle FFmpeg by default. Review the OS SDK and platform libraries under
their own distribution terms. See [mobile build instructions](../../apps/mobile/README.md)
and [platform support](../PLATFORMS.md).

## Repeating the review

The 2026-12-28 Windows and Linux OSV checks covered 817 locked public crates
with all workspace features. No in-scope vulnerabilities were reported.
Bincode and Windows Chrono remain unmaintained. The opt-in relay server test
dependencies introduced no additional OSV findings. The Zbus advisory remained
outside both target graphs.

Run npm audit and npm run audit:rust for each release target. Generate Cargo metadata with cargo metadata --locked --format-version 1 --filter-platform <target> and inspect package license and license_file fields. Follow the dependency edges for the intended application and enabled features, and inspect bundled native libraries and notices separately. Review the actual distribution notices, native runtime binaries and platform-specific graphs before publishing.

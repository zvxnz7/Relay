# Relay native renderer

This standalone Rust crate connects the Relay capture, H.264 and input engines to native presentation. It has no sockets, authentication, pairing, Tauri or frontend dependencies. The demo runs a complete local pipeline through a bounded in-process channel.

## Architecture

The producer captures a selected monitor, encodes complete H.264 access units and sends them to an `EncodedSink`. An `EncodedSource` delivers configuration, packets, discontinuities, errors and end-of-stream to a `Consumer`. The consumer decodes and presents on the calling thread. The demo runs the producer on a separate thread.

| Component                | Responsibility                                                                              |
| ------------------------ | ------------------------------------------------------------------------------------------- |
| `pipeline::run_producer` | Capture, pace, encode, reconfigure and drain the encoder                                    |
| `stream`                 | Bounded local channel, access-unit delivery and cancellation, keyframe and bitrate controls |
| `pipeline::Consumer`     | Decode, recover at IDR, drain on end and submit frames                                      |
| `NativeRenderer`         | Native window, presentation, cursor and optional performance overlay                        |
| `Viewport`               | Physical-pixel scaling, cropping and pointer mapping                                        |
| `ViewInputRouter`        | Assign a physical monitor to a remote target and restrict routing to the displayed video    |

On Windows, the renderer uses a D3D11 flip-model swap chain, a frame-latency waitable object and the D3D11 video processor for scaling, NV12 conversion and composition. It can present a retained D3D11 decoder surface on the decoder's device. CPU BGRA frames use a reusable upload texture. Native video processing avoids a CPU readback for the verified same-device path. A separate GPU is not automatically shared across adapters.

The Linux renderer uses X11 ZPixmap uploads and CPU scaling. It supports a suitable X11 or XWayland window but has no native Wayland presentation or GPU texture import. VA-API decoder output currently downloads to BGRA. X11 rendering requires a little-endian 32-bit TrueColor visual. Linux display capture and Wayland portal prerequisites are described in [relay-media](../relay-media/README.md).

Native D3D11 was chosen for direct interoperability with the Windows capture and decoder surfaces. A future wgpu renderer could broaden backend coverage, but importing D3D11 NV12 surfaces and synchronizing ownership would require platform-specific work. Browser video playback is outside this crate.

## Build

Rust 1.88 or newer is required. Relay uses one root workspace and lockfile. The optional `native-ffmpeg` feature links FFmpeg libraries through `ffmpeg-sys-next`. Install or provide compatible FFmpeg development headers and shared libraries, libclang for bindgen, and the platform C toolchain. The Windows validation used FFmpeg 9.1 shared libraries and MSVC with the Windows SDK. The Linux validation used Ubuntu FFmpeg 6.1 libraries and Rust 1.88.

For Windows, set the paths in the current shell to your own FFmpeg distribution. Its `include`, `lib` and `bin` directories must match the target architecture. Ensure libclang is discoverable in the build environment.

```powershell
$env:FFMPEG_DIR = 'C:\path\to\ffmpeg-shared'
$env:PATH = "$env:FFMPEG_DIR\bin;$env:PATH"
$env:CARGO_BUILD_JOBS = '4'
cargo test --locked --manifest-path crates/relay-render/Cargo.toml --all-targets
cargo clippy --locked --manifest-path crates/relay-render/Cargo.toml --all-targets -- -D warnings
cargo build --features native-ffmpeg --locked --release --manifest-path crates/relay-render/Cargo.toml
```

On Linux, FFmpeg development libraries and libclang must be available to the build. Set `FFMPEG_DIR` when using a private FFmpeg prefix. Set `LIBCLANG_PATH` or `BINDGEN_EXTRA_CLANG_ARGS` if libclang cannot find the compiler's builtin headers. Runtime shared libraries must be discoverable by the dynamic loader.

```sh
export CARGO_BUILD_JOBS=4
cargo test --locked --manifest-path crates/relay-render/Cargo.toml --all-targets
cargo clippy --locked --manifest-path crates/relay-render/Cargo.toml --all-targets -- -D warnings
cargo build --features native-ffmpeg --locked --release --manifest-path crates/relay-render/Cargo.toml
```

## Demo

Commands assume the repository root and the build environment above. Replace monitor indices after listing the current layout. The demo refuses a shared physical source and destination, including mirrored bounds.

```text
cargo run --features native-ffmpeg --release --locked --manifest-path crates/relay-render/Cargo.toml -- --list-monitors
cargo run --features native-ffmpeg --release --locked --manifest-path crates/relay-render/Cargo.toml -- --list-encoders
cargo run --features native-ffmpeg --release --locked --manifest-path crates/relay-render/Cargo.toml -- --source synthetic --destination 0 --width 640 --height 360 --fps 30 --encoder libx264 --decoder software --duration 3 --overlay
cargo run --features native-ffmpeg --release --locked --manifest-path crates/relay-render/Cargo.toml -- --source 1 --destination 0 --mode fullscreen --width 1920 --height 1080 --fps 60 --bitrate 12000000 --encoder h264_amf --path gpu --decoder d3d11va --duration 3 --overlay
```

For measured path selection, add `--calibrate --calibration-seconds 1` to an automatic-path demo. Use `--animate-source` to temporarily cover the source monitor with a deterministic moving test pattern. The source window closes at the end of the run. Use `--headless` to decode without a presentation window. `--mode windowed` and `--mode fullscreen` select presentation modes. `--scaling` accepts `fit`, `fill`, `stretch` and `one-to-one`. `--change-bitrate` requests a change halfway through the run.

`--input simulate` sends synthetic routing events to an in-memory destination. `--input observe` starts passive native capture for the duration of the demo and never suppresses or injects input. Both require two monitors. Move the pointer across the view to observe routing. The demo never enables suppression. The input engine's emergency shortcut is Ctrl+Alt+Shift+F12. Stop capture on window or layout changes and deliver all releases before rebuilding the router.

Use `--gpu-stats` to sample NVIDIA device-wide utilization and memory through `nvidia-smi`. This includes other applications. `--report path` writes the same report printed at completion. Run short benchmarks sequentially when other applications use the GPU.

## Windows measurements

The earlier pipeline used CPU staging and external FFmpeg processes. The historical measurements showed substantial time in capture, encoding and software decoding. The Task 004 baseline also showed 28.277 ms in encoding and 71.112 ms in software decoding. These timings include the adapter and pipe work. The native path keeps codec sessions open, limits work before readback, reuses capture textures and decodes to D3D11 surfaces. The individual contribution of each change was not isolated.

The Windows path keeps capture and conversion on the display adapter. The GPU encoder accepts only textures on that device. Cross-adapter sharing was evaluated through the actual device initialization path and failed for NVENC on the AMD adapter. The measured CPU readback path is available when the NVIDIA encoder is selected.

The [full reports](benchmarks/windows-task004.md) contain per-stage mean, median, p95 and p99 timings, source counters, drops, process CPU, peak RSS, bitrate and NVIDIA device-wide samples. Runs lasted approximately three seconds on Windows 11 with a Ryzen 7 7800X3D, AMD integrated display graphics and an RTX 4070. The source was the 2560×1440 144 Hz AMD display and the destination was the 1920×1080 240 Hz AMD display. The source used the moving GPU pattern. The RTX was concurrently occupied by another workload. All runs used the D3D11VA decoder, fullscreen presentation, vsync and the overlay.

| Requested output | Encoder and input    | Captured / encoded / presented FPS | Mean encode ms | Mean ready-to-present ms | Ready-to-present p50 / p95 / p99 ms |
| ---------------- | -------------------- | ---------------------------------- | -------------- | ------------------------ | ----------------------------------- |
| 1080p60          | AMF, same-device GPU | 60.05 / 60.05 / 59.06              | 8.757          | 9.872                    | 8.178 / 14.742 / 31.545             |
| 1080p120         | AMF, same-device GPU | 86.59 / 86.59 / 80.62              | 11.048         | 24.251                   | 23.565 / 40.480 / 49.294            |
| 1440p60          | AMF, same-device GPU | 60.53 / 58.54 / 57.54              | 8.428          | 9.149                    | 8.109 / 12.780 / 22.779             |
| 1440p120         | AMF, same-device GPU | 92.10 / 92.10 / 91.10              | 10.372         | 14.260                   | 12.661 / 28.591 / 35.469            |
| 4K60             | AMF, same-device GPU | 48.76 / 48.76 / 47.77              | 30.524         | 38.170                   | 31.399 / 75.379 / 138.479           |
| 1080p60          | NVENC, CPU readback  | 60.07 / 60.07 / 60.07              | 7.846          | 8.842                    | 7.908 / 10.405 / 43.124             |
| 1440p60          | NVENC, CPU readback  | 60.23 / 60.23 / 60.23              | 8.577          | 9.658                    | 8.844 / 10.738 / 41.080             |

The 4K run scaled a 1440p source. No physical 4K display was available. The 120 FPS and 4K goals were not met. The 60 FPS runs were close to the requested rate over these short samples. Stream overflow and IDR recovery account for some differences between encoding and presentation counts. The reports record capture rate limiting separately from channel loss and OS-coalesced updates.

Same-device AMF capture dispatch averaged about 0.006 ms at 1080p60, versus 5.396 ms for the CPU readback path used with NVENC. Adding capture processing to ready-to-present latency gives approximately 9.878 ms for AMF and 14.238 ms for NVENC at 1080p60. At 1440p60 the corresponding values are approximately 9.155 ms and 15.025 ms. This supports preferring same-device AMF on this machine. The CPU path remains available for explicit NVENC selection. Hardware selection uses initialization probes and a same-device preference. It does not automatically benchmark all adapters at startup. Opt in with `--calibrate` to measure the same-device GPU path and CPU readback with NVENC on Windows, with automatic CPU encoding as a fallback. Candidates run sequentially for 0.25 to 3 seconds each. Calibration prefers the lowest mean capture-plus-encode time among candidates reaching 90% of the requested FPS, then the highest FPS if none qualify. It requires moving content and excludes decoding and presentation. Use `--animate-source` for a repeatable source. The results describe a short sample under current load.

The historical Task 003 media report recorded 18.25, 21.74 and 22.90 encoded FPS at 1080p60, 1440p60 and 1440p120. Its supplemental 1080p60 run reached 52.22 FPS. Historical capture, encode and software decode timings were approximately 35–42, 60–69 and 135–165 ms. Those runs used different content, codec paths and workloads, so the numbers do not establish an isolated speedup. A Task 004 pre-change 1080p60 run reached 58.52 encoded FPS with 3.532 ms capture, 28.277 ms encode and 71.112 ms software decode.

### Measurement definitions

Capture time begins after DXGI acquisition and measures CPU work to make the frame available. GPU copy submission is asynchronous, so this is not GPU completion time. OS source age is reported separately. Encode time includes conversion and waiting for the packet. Decode time runs from submission to decoded surface or BGRA receipt. Presentation measures native submission, including any swap-chain wait. Ready-to-present starts after capture returns and ends at presentation submission. It excludes capture work, physical scanout and network transit. Queue wait is measured separately.

CPU is process usage relative to one logical core. Peak RSS covers the demo process, including its animation thread. NVIDIA samples are device-wide and cannot attribute usage to Relay. AMD GPU utilization was not measured. The moving pattern is reproducible and relatively simple, so actual bitrate may fall below the configured target.

To reproduce a run, add `--animate-source --gpu-stats --report <file>` to the physical-monitor command above. For NVENC on the tested mixed-GPU machine, use `--encoder h264_nvenc --path cpu`. Repeat at the desired resolution and FPS with the corresponding bitrate. The source and destination must remain distinct.

The Windows benchmark script runs the seven cases sequentially and temporarily covers the source monitor with a moving pattern. Build the release demo first. The script accepts an explicit executable path when using a shared Cargo target directory.

```powershell
./crates/relay-render/benchmarks/windows-task004.ps1 -Source 1 -Destination 0 -OutputDirectory ./relay-benchmark-results
```

## Input integration

Create a `ViewInputRouter` with the current physical display list, destination ID, authenticated remote target and initial pointer position. Create a `Viewport` from the decoded size and native client size, then call `set_viewport` with the physical client bounds. This limits activation to visible video pixels on the assigned monitor. It prevents letterbox areas and window chrome from taking control. The router retains the input engine's hysteresis, held-key tracking and emergency release.

For a pure simulation, pass events to `ViewInputRouter::handle`. For native capture, pass `into_native()` to the input engine's explicitly started capture session and apply `map_routing` to each routing notice before forwarding actions. Preserve `ReleaseAll` and `Emergency` even when the pointer leaves the image. Observe mode is safe for demonstrations. Only the authenticated host should explicitly enable suppression. Never send observed events to a live target while local input is also active.

The viewport restriction is a snapshot. On window moves, resize, DPI changes, topology changes or a new video geometry, stop capture, deliver releases and rebuild the router with new physical bounds. The input engine must retain its heartbeat, timeout and emergency protections. Remote injection uses the existing input session and its reliable release path.

## Transport and application integration

1. On the remote workstation, enumerate displays and create a `ProducerConfig`. Call `run_producer` on a dedicated worker with an implementation of `EncodedSink`. Authenticate and authorize the session through Relay before opening capture.
2. Carry `StreamConfig`, complete Annex B access units, `access_unit`, presentation and decode timestamps, keyframe flags and cursor metadata over the existing authenticated transport. `sequence` identifies the source frame and may skip during pacing. `access_unit` identifies encoded delivery order. Never serialize `Instant` fields or local latency measurements as clocks.
3. Deliver initialization, changed configuration, IDR requests, bitrate controls, cancellation, errors and input releases reliably and in order. The media adapter may drop stale pictures under pressure. After losing a reference picture, discard dependent pictures, emit a discontinuity and request an IDR. Resume only with matching configuration and a complete IDR. Bound reassembly and payload sizes in the transport.
4. On the controller, implement `EncodedSource` and call `Consumer::step` on the presentation thread. The source must detect gaps and emit `Discontinuity` before subsequent dependent packets. Map `StreamControl` requests to the existing reliable control path. Do not block a network receive loop on rendering.
5. On Windows, create a native child HWND owned by the application and use `NativeRenderer::attach` on its window thread. The host owns the message loop and must keep the HWND valid until the renderer is dropped. Keep D3D11 surfaces alive through submission. A detached native window can use `NativeRenderer::open`. The Linux X11 renderer currently owns its window.
6. On shutdown, cancel the producer, stop native input capture, deliver releases, drain or discard the bounded stream as appropriate, and release renderer resources before destroying the window. Rebuild on display changes and on reconnect, create a fresh consumer and control session and start with a new IDR.

## Dependencies and limitations

FFmpeg licensing depends on the selected build. The Windows test distribution was a GPL-enabled shared build with libx264. FFmpeg's LGPL-only configurations have different obligations. Linking or distributing GPL-enabled FFmpeg and x264 requires a licensing review. H.264 patent obligations can also apply by jurisdiction and distribution model. See [FFmpeg legal information](https://ffmpeg.org/legal.html). Hardware codecs require the appropriate existing vendor drivers and runtime libraries. No driver installation is performed by Relay.

The verified Windows path uses one device for capture and AMF encoding. Direct NVENC input on the AMD display adapter failed. The NVENC comparison used a CPU readback and upload to the separate NVIDIA adapter. Media Foundation and QSV availability depends on the FFmpeg build and driver. Runtime bitrate updates are enabled for NVENC. Other native encoders reopen on a requested bitrate change and produce a new IDR.

Linux code compiled and passed tests on `zvserver` using private dependencies. An authenticated local-only Xvfb session exercised X11 capture, software H.264 and X11 presentation. This establishes virtual X11 behavior. Physical Ubuntu capture, VA-API hardware decode, native Wayland portal consent and GPU rendering remain unverified. The isolated X11 render run reached 30.34 presented FPS at 640×360. The debug-mode capture run reached 11.32 encoded FPS while a separate virtual source was moving. These figures are functional checks, not hardware performance targets.

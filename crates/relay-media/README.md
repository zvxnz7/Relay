# Relay media engine

This standalone Rust crate captures a selected desktop output and encodes or decodes H.264. It has no transport, authentication, pairing or application dependencies. The [native renderer](../relay-render/README.md) provides the complete local pipeline and current benchmark results.

## Interfaces

| Interface                                      | Purpose                                                                                          |
| ---------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| `enumerate_displays`, `open_capture`           | Enumerate physical outputs and open a CPU BGRA capture session                                   |
| `CaptureSession`                               | Request updates with a timeout, optionally limit capture work, inspect counters and stop         |
| `GpuCaptureSession`, `GpuFrame`                | Windows DXGI capture with a bounded D3D11 texture lease                                          |
| `RawFrame`, `MediaTime`, `Cursor`, `Rect`      | Frame pixels, session-relative monotonic microseconds, cursor and dirty-region metadata          |
| `NativeEncoder`                                | Persistent in-process H.264 encoding from CPU BGRA, with IDR requests, reconfiguration and drain |
| `NativeGpuEncoder`                             | Windows same-device D3D11 input, GPU conversion to NV12 and hardware encoding                    |
| `NativeDecoder`, `NativeDecodedFrame`          | Persistent H.264 decoding to a retained D3D11 surface or CPU BGRA                                |
| `EncoderConfig`, `CodecConfig`, `EncodedFrame` | Validated format, SPS/PPS, complete Annex B access units and timestamps                          |
| `native_encoder_capabilities`                  | List encoders compiled into the linked FFmpeg libraries                                          |

Enable `native-ffmpeg` for the native codec interfaces. A compiled encoder can still fail to open on a particular device. `NativeEncoder::new` and `NativeGpuEncoder::new` perform the actual initialization. Retain the selected backend and test a frame before declaring hardware available.

The original `Encoder`, `Decoder`, `list_encoders` and `probe_encoder` remain available. They use an external FFmpeg executable and retain the earlier API. Set `RELAY_FFMPEG` to its path when it is not on `PATH`. The native pipeline avoids per-session subprocess pipes.

## Capture and encoding

Windows capture uses DXGI Desktop Duplication on the adapter driving the selected monitor. It reuses capture textures and exposes cursor and dirty-rectangle metadata. The GPU path permits three outstanding texture leases. When all are held, the new frame is dropped. Frame-rate limiting happens before texture copies or CPU readback. The CPU path uses a reusable staging texture and supports rotated output. The GPU path falls back to CPU for rotation or unavailable same-device encoding. Re-enumerate after a topology change. Capture sessions attempt to recreate duplication after an interruption.

The Windows GPU encoder uses a D3D11 video processor to scale BGRA to NV12 on the capture device. AMF was verified with the AMD display adapter. The RTX 4070 could not accept an AMD-device texture directly. The working NVENC path uses CPU readback and upload to the NVIDIA encoder. No cross-adapter shared texture implementation is provided. Dirty rectangles are reported as metadata and are not used to encode partial pictures.

The native codec path disables B frames and requests low-delay operation. It retains codec sessions for normal frames and IDR requests. NVENC accepts runtime bitrate changes through the codec context. Other native encoders require a session replacement for bitrate changes. Resolution changes replace the encoder and start a new IDR with parameter sets. `finish` signals end of stream. Drain `receive` until it returns `None`, retrying `finish` after draining if it returns `Backpressure`.

On Windows, automatic GPU selection tries AMF, Media Foundation and NVENC on the capture device. The CPU encoder path tries NVENC, AMF, Media Foundation, QSV and x264. The Linux native encoder currently selects x264 automatically. Native VA-API encoding is not implemented. The original executable-based encoder supports VA-API where the local FFmpeg and driver support it. QSV, AMF, Media Foundation and NVENC availability depends on the platform build and device.

The decoder tries D3D11VA on Windows or VA-API on Linux in automatic mode, then software if device initialization fails. A driver may fail later when the first picture is decoded. The renderer consumer handles this by reopening in software and requesting an IDR. D3D11 surfaces retain their FFmpeg frame until the consumer drops it. VA-API surfaces currently transfer to CPU memory. The decoder accepts ordered, non-reordered access units and bounds pending work and decoded dimensions. Call `discontinuity` after loss and resume with an IDR. Call `finish` and drain on orderly shutdown.

The CPU fallback uses a reusable staging texture with a synchronous map. An asynchronous staging ring is not implemented. Windows Graphics Capture remains a possible source for window capture and other desktop scenarios. Desktop Duplication was retained for monitor capture, its adapter association and update metadata.

## Linux capture

X11 capture uses XRandR, XDamage and X11 image retrieval. It requires an authorized X11 server. Some XWayland outputs reject image retrieval. Headless systems need a configured virtual display or a portal-provided source.

`open_wayland_capture` requests monitor consent through the desktop screencast portal. It uses the returned PipeWire node through GStreamer `gst-launch-1.0`, with the PipeWire, video conversion, scaling and file-descriptor sink elements installed. The queue is bounded and leaky. Portal consent, native Wayland capture and hardware encoding still require testing on a real desktop. The SSH validation used an isolated Xvfb server and did not verify physical hardware.

## Build and tests

Rust 1.88 or newer is required. The default legacy API needs the FFmpeg executable at runtime. Native codecs additionally require compatible FFmpeg development libraries, headers, libclang and a C toolchain. The Windows test used FFmpeg 9.1 shared libraries with MSVC and the Windows SDK. The Linux test used FFmpeg 6.1 development libraries. Set `FFMPEG_DIR` to a matching private prefix if needed, and make its shared libraries discoverable at runtime.

```text
cargo fmt --manifest-path crates/relay-media/Cargo.toml --all -- --check
cargo check --locked --manifest-path crates/relay-media/Cargo.toml --all-targets --features native-ffmpeg
cargo clippy --locked --manifest-path crates/relay-media/Cargo.toml --all-targets --features native-ffmpeg -- -D warnings
cargo test --locked --manifest-path crates/relay-media/Cargo.toml --features native-ffmpeg
```

The following opt-in tests require an interactive Windows desktop and the specified hardware. Capture tests need a desktop update within five seconds.

```powershell
$env:RELAY_TEST_GPU_ENCODER = 'h264_amf'
$env:RELAY_TEST_MONITOR = '0'
try { cargo test --locked --manifest-path crates/relay-media/Cargo.toml --features native-ffmpeg --test gpu_capture -- --nocapture } finally { Remove-Item Env:RELAY_TEST_GPU_ENCODER; Remove-Item Env:RELAY_TEST_MONITOR }
$env:RELAY_TEST_NVENC = '1'
$env:RELAY_TEST_D3D11 = '1'
try { cargo test --locked --manifest-path crates/relay-media/Cargo.toml --features native-ffmpeg --test native_codec optional_windows_hardware_roundtrip -- --nocapture } finally { Remove-Item Env:RELAY_TEST_NVENC; Remove-Item Env:RELAY_TEST_D3D11 }
```

The original demo remains available for capture, local recording and preview through the executable-based API.

```text
cargo run --release --locked --manifest-path crates/relay-media/Cargo.toml --bin relay-media-demo -- --list-displays
cargo run --release --locked --manifest-path crates/relay-media/Cargo.toml --bin relay-media-demo -- --list-encoders --probe
cargo run --release --locked --manifest-path crates/relay-media/Cargo.toml --bin relay-media-demo -- --synthetic --width 640 --height 360 --fps 30 --encoder libx264 --duration 2 --decode --output pattern.h264
```

The native renderer demo and its benchmark commands are documented in [relay-render](../relay-render/README.md). Its measurements include stage timing, queue behavior and resource use. It supports a separate source monitor and destination window.

## Lifecycle and integration

Open and use each session on its owning worker. Capture timestamps are session-relative and strictly increasing. Raw frames can be dropped before encoding. The transport must preserve complete access-unit boundaries and decode order. Use the existing authenticated transport for configuration, control and media. On loss, discard dependent pictures, request an IDR and resume with matching configuration. On shutdown, stop capture, drain the encoder and decoder with a deadline, and release the sessions. The renderer crate provides reusable sink and source interfaces for this integration.

## Licensing and platform status

The FFmpeg build determines codec availability and licensing. A GPL-enabled build or libx264 may impose GPL obligations. Review the [FFmpeg licensing guidance](https://ffmpeg.org/legal.html) and applicable H.264 patent requirements before distribution. Hardware encoding and decoding need the corresponding vendor drivers and runtime libraries. The application does not install drivers or change system settings.

Windows 11 testing verified DXGI to same-device AMF, separate-adapter NVENC through CPU input, NVENC bitrate and IDR requests, D3D11VA output, and software H.264 round trips. Media Foundation produced an H.264 stream in a separate test, with software decoding verified. Linux compilation and software round trips passed on `zvserver`, with X11 capture and rendering tested on private Xvfb. Native Wayland, physical Ubuntu displays and VA-API hardware require further validation.

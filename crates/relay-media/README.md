# Relay media engine

This standalone Rust crate captures a selected desktop output and produces H.264 access units. It can decode ordered access units to BGRA for local testing. It has no networking, authentication, application state, or Tauri dependencies. The nested Cargo workspace is intentionally independent of the application workspace.

## Status

Windows DXGI Desktop Duplication and NVIDIA NVENC have been exercised on an interactive Windows 11 desktop. The displays on that machine belong to the AMD integrated adapter and encoding runs on the RTX 4070. The current pipeline reads the display texture back to CPU memory before FFmpeg uploads the converted image to the encoder. It does not provide direct cross-adapter GPU texture sharing.

Linux X11 capture and software encoding and decoding have been exercised under a private Xvfb server in WSL. Linux code also compiles and its unit tests pass there. This does not validate capture on an Ubuntu desktop, a Wayland compositor, or Linux hardware encoding. The Wayland portal backend is implemented and compiled, and awaits real desktop validation.

## Architecture

| Component | Responsibility |
| --- | --- |
| `capture` | Enumerate displays, open and stop a selected source, deliver frame updates and metadata |
| `frame` | Define sizes, monotonic timestamps, immutable BGRA buffers, cursor shapes and dirty rectangles |
| `codec` | Probe FFmpeg encoders, run low-latency H.264 encoding and ordered decoding, expose configuration and statistics |
| `queue` | Bound pending work, evict stale raw frames and reject compressed input when full |
| `relay-media-demo` | Exercise capture, encoding, optional decoding, local recording and preview |

The public entry points are exported from the crate root.

* `enumerate_displays` returns `Display` values with IDs, bounds, dimensions, adapter names and refresh rates when available. IDs refer to the current desktop configuration.
* `open_capture` returns a `CaptureSession`. Call `next_frame(timeout)` for an update or `None` on timeout. Call `stop` to release resources. After an interruption, a later Windows call attempts to recreate duplication for the same display ID. Re-enumerate and reopen if the output disappeared or its ID changed.
* `open_wayland_capture` asks the compositor to select a monitor and returns its display and session. The portal controls selection and permissions. Its output is scaled to the requested size.
* `RawFrame` contains top-down, tightly packed BGRA8 pixels, a sequence number, a session-relative monotonic microsecond timestamp and optional cursor and capture metadata. Cloning the pixel buffer is inexpensive. `with_cursor_composited` renders a separately reported cursor when required.
* `EncoderConfig` specifies input and output dimensions, frame rate, target bitrate and encoder choice. Output dimensions must be even. `list_encoders` reports what FFmpeg was built with. `probe_encoder` initializes and encodes a frame at the requested size. Automatic selection probes candidates before choosing one.
* `Encoder::submit` accepts raw frames and can evict stale queued frames. `receive` returns Annex B H.264 access units with sequence, timestamp, keyframe flag and measured latency. IDR frames carry `CodecConfig` with SPS and PPS. `stats` reports submissions, drops, output bytes and accumulated encode latency.
* `request_keyframe`, `set_bitrate` and `reconfigure` restart the FFmpeg process. The restart discards in-flight frames and the next output starts with an IDR. A failed reconfiguration leaves the encoder stopped. Valid timestamps must continue increasing across restarts.
* `Decoder` accepts ordered H.264 access units and produces timestamped BGRA frames. It changes size on an IDR with new configuration. After corruption or a discontinuity, call `reset` with a current configuration and wait for an IDR. Explicit D3D11VA and VA-API modes require hardware decoding and download the result to CPU memory.

Raw input queues hold two waiting frames. Compressed input rejects overflow so reference frames are never silently lost. Codec output holds eight frames and fails the session if it is not drained. The codec adapter also bounds its timestamp bookkeeping. Drain output regularly, including while shutting down. Call `finish` and receive until `is_finished` is true to flush. Dropping a session cancels its owned processes.

FFmpeg runs as an owned subprocess. Its local pipes carry raw BGRA and fragmented MP4 for encoding. The adapter extracts Annex B access units and associates them with the submitted timestamps. Decoding uses a local H.264 pipe. These formats are implementation details of the subprocess adapter. Relay can pass access units and metadata through its existing transport. The low-latency configuration disables B frames and expects one ordered output per submitted frame. Reordered streams are rejected.

## Platform choices and investigation

### Windows

DXGI Desktop Duplication was selected for monitor streaming. The backend enumerates outputs on each adapter and creates a D3D11 device on the owning adapter. It uses `AcquireNextFrame` and `ReleaseFrame`, copies BGRA surfaces to a reusable staging texture and honors output rotation. It reports dirty rectangles, cursor shape and position, accumulated updates and protected-content masking. Pointer-only updates reuse the previous CPU image. Display mode changes and access loss trigger duplication recreation on the next call.

Windows Graphics Capture also supports window capture and compositor-mediated capture. It uses a frame pool and has different consent and platform requirements. It is not implemented here. HDR capture and tone mapping are outside this SDR prototype. Secure desktops, protected content, disconnected sessions and driver restrictions can prevent capture. Windows may limit simultaneous duplication sessions.

The owning display adapter may differ from the encoder adapter. A future zero-copy path needs compatible shared resources, synchronization, format conversion and a tested transfer path across adapters. Same-adapter D3D11 input to a hardware encoder can avoid readback. The current FFmpeg subprocess interface accepts CPU frames, so it cannot pass a D3D11 texture directly.

### Linux

The X11 backend uses RandR to enumerate outputs and detect changes, XDamage to receive updates and XFixes for cursor metadata. It reads changed root-window regions using `GetImage` and converts the server pixel format to BGRA. X11 access depends on the display server and its authorization. Xwayland does not expose the full compositor desktop through the root window. Use the portal backend for Wayland.

The Wayland backend requests monitor consent through `xdg-desktop-portal` using ashpd, opens the authorized PipeWire remote and runs GStreamer's `pipewiresrc`, conversion, scaling and a leaky queue. The compositor controls available sources and update rate. Cursor pixels are embedded by the portal. The current pipe supplies arrival timestamps and CPU pixels. It does not preserve PipeWire presentation timestamps or DMA-BUF textures. The portal requires a running desktop session and a working compositor-specific portal backend.

Xvfb and Xorg virtual outputs can support headless testing when configured as an actual X server. A headless machine without a display or compositor has no desktop to capture. WSLg Xwayland is not a substitute for validating native Ubuntu capture. Virtual display setup and permissions remain the host administrator's responsibility.

### Encoding and decoding

H.264 is the initial interoperable codec. The adapter supports FFmpeg encoders for NVENC, Intel QSV, AMD AMF, Windows Media Foundation, Linux VA-API and libx264 where compiled into the local FFmpeg build. The default order favors NVENC on Windows and VA-API on Linux before software fallback. Platform availability and driver initialization are checked with a real probe. A successful small probe does not guarantee a larger configuration works.

The encoder uses low-latency presets where available, no B frames, a bounded GOP and a constrained bitrate. CPU conversion produces limited-range BT.709 4:2:0 video. The encoder can scale to a different output size. The hardware backends are exposed through FFmpeg and are not independently implemented in Rust. HEVC and AV1 are future options that need separate capability negotiation and codec configuration.

NVENC and D3D11VA were verified on Windows. AMF and the Media Foundation hardware encoder also produced playable H.264 in short 640×360 synthetic tests. FFmpeg reported successful AMF initialization via D3D11 and selected the AMD hardware transform for Media Foundation. QSV initialization failed on this machine. Linux VA-API hardware operation remains unverified. The x264 and software decoder round trip was verified on Windows and Linux. An FFmpeg listing alone does not establish hardware availability. The automatic decoder may fall back to software. Use the explicit decoder modes when validating hardware.

## Build and runtime requirements

* Rust 1.88 or later and Cargo. Windows requires the standard MSVC Rust toolchain and Windows SDK build environment.
* A recent FFmpeg executable with the desired H.264 encoder and decoder. Use `RELAY_FFMPEG` to specify its path if it is not on `PATH`. Encoder options vary by FFmpeg version and build.
* A working display driver and the corresponding encoder runtime for hardware acceleration. Set `RELAY_VAAPI_DEVICE` to choose a Linux render node when `/dev/dri/renderD128` is unsuitable.
* Linux X11 needs a reachable X server with RandR, XDamage and XFixes. Wayland needs the screen cast portal, PipeWire, `gst-launch-1.0`, and the GStreamer PipeWire and video plugins.
* Optional live preview needs `ffplay` on `PATH`. Optional NVIDIA telemetry needs `nvidia-smi` on `PATH`.

Run these commands from the worktree root.

```text
cargo build --release --manifest-path crates/relay-media/Cargo.toml
cargo fmt --manifest-path crates/relay-media/Cargo.toml -- --check
cargo clippy --manifest-path crates/relay-media/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path crates/relay-media/Cargo.toml
```

The two platform-independent ignored integration tests need an interactive display and FFmpeg with libx264. They exercise native capture, a second display when present, software encoding and decoding, keyframes, bitrate changes and resolution changes. Linux also has an optional X11 damage test. Set `RELAY_TEST_X11_DAMAGE=1` only with an isolated X server to test window updates. That test creates and removes a small window.

```text
cargo test --manifest-path crates/relay-media/Cargo.toml -- --include-ignored --test-threads=1
```

## Demonstration

```text
cargo run --release --manifest-path crates/relay-media/Cargo.toml --bin relay-media-demo -- --list-displays
cargo run --release --manifest-path crates/relay-media/Cargo.toml --bin relay-media-demo -- --list-encoders
cargo run --release --manifest-path crates/relay-media/Cargo.toml --bin relay-media-demo -- --list-encoders --probe
cargo run --release --manifest-path crates/relay-media/Cargo.toml --bin relay-media-demo -- --monitor 0 --width 1920 --height 1080 --fps 60 --bitrate 12000000 --encoder h264_nvenc --duration 3 --decode --output capture.mp4
cargo run --release --manifest-path crates/relay-media/Cargo.toml --bin relay-media-demo -- --synthetic --width 640 --height 360 --fps 30 --encoder libx264 --duration 2 --decode --preview --output pattern.h264
```

On a Wayland desktop, use the compositor's selection dialog.

```text
cargo run --release --manifest-path crates/relay-media/Cargo.toml --bin relay-media-demo -- --portal --width 1920 --height 1080 --fps 60 --encoder auto --duration 3 --decode --output portal.mp4
```

Use `--decoder d3d11va` on Windows or `--decoder vaapi` on Linux with `--decode` to require the corresponding hardware decoder. Use `--gpu-stats` to sample NVIDIA device-wide utilization. Use `--no-cursor` to omit a separately reported cursor and `--overwrite` to replace an output file. See `--help` for all options.

The demo writes Annex B for a non-MP4 output name. MP4 output is remuxed into a playable fragmented file with nominal frame spacing. Dropped frames can shorten its playback duration. The media API retains actual timestamps for the transport integration. The demo repeats the latest captured image at the requested cadence when the desktop is unchanged. Capture update FPS and encoded FPS therefore measure different things.

## Measurements and validation

Measurements are short release-mode runs on Windows 11, Ryzen 7 7800X3D, RTX 4070 12 GB and AMD integrated graphics. The attached displays were 1920×1080 at 240 Hz and 2560×1440 at 144 Hz. Another workload was using most of the NVIDIA GPU memory. Each run used NVENC and local software decoding. See the table below for actual measurements. Values include process and pipe overhead.

| Requested mode | Target bitrate | Capture updates/s | Encoded frames/s | Queue drops | Actual Mbit/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1920×1080 at 60 | 12 Mbit/s | 18.57 | 18.25 | 2 | 3.650 |
| 2560×1440 at 60 | 18 Mbit/s | 17.78 | 21.74 | 1 | 6.521 |
| 2560×1440 at 120 | 24 Mbit/s | 23.40 | 22.90 | 0 | 4.581 |

| Requested mode | Capture processing | Encode | Decode | CPU | Peak summed RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1920×1080 at 60 | 41.722 ms | 68.209 ms | 165.302 ms | 19.4% | 324.1 MiB |
| 2560×1440 at 60 | 42.350 ms | 69.354 ms | 149.999 ms | 22.3% | 442.1 MiB |
| 2560×1440 at 120 | 35.270 ms | 60.424 ms | 135.504 ms | 16.2% | 399.3 MiB |

The runs lasted 3.124, 2.024 and 2.008 seconds respectively. All three missed the requested encoded frame rate under the observed concurrent workload. A supplemental 1080p60 run with telemetry enabled encoded 52.22 frames/s and measured 8.270 ms capture processing, 28.724 ms encoding and 75.944 ms decoding. It used 10.445 Mbit/s, 46.9% of one CPU core and 329.6 MiB peak summed RSS. Device-wide GPU utilization samples were 29–49%, encoder utilization was 5–6%, and device memory was 11,616–11,796 MiB. The variation indicates that these runs cannot establish an isolated throughput ceiling.

Capture FPS counts source updates. Encoded FPS divides the final encoded frame count by the capture interval, including frames drained after capture. Encode latency runs from submission to packet receipt inside the adapter. Decode latency runs from submission to BGRA receipt. Capture processing time measures surface acquisition work after DXGI acquisition, excluding the wait for an update. OS source age is recorded separately when a presentation timestamp is available. CPU is summed process-tree usage, with 100% representing one logical CPU. Peak RSS is summed across the process tree and may count shared pages more than once. Bitrate is actual H.264 bytes divided by the capture interval.

The 4K60 target was not measured because no 4K display was attached and GPU memory headroom was limited. NVIDIA utilization samples are device-wide and include the concurrent workload. These short measurements are not a sustained performance guarantee.

Windows formatting, Clippy, unit tests and both live integration tests passed. The capture test opened both attached outputs concurrently. Linux compilation, Clippy checks, unit tests, Xvfb capture, X11 damage tracking and software round-trip tests passed under WSL. A private 1280×720 Xvfb display was captured, scaled to 640×360, encoded with x264, decoded and written to playable MP4. Its static desktop produced one source update and approximately 45 encoded and decoded frames during the 1.5-second run. A WSLg Xwayland capture attempt failed at `GetImage`, leading to an explicit unsupported-source check. Ubuntu desktop capture, portal consent, Linux hardware encoding, physical display changes and HDR remain unverified.

## Integration after the networking milestone

1. On the remote workstation, enumerate displays and open the selected ID. For Wayland, obtain portal consent and retain the returned session. Keep capture and codec work off the UI thread.
2. Obtain the first frame and construct an `EncoderConfig` using its size, the negotiated output size, FPS and bitrate. Create the encoder and inspect `kind` to record the selected implementation.
3. Submit frames at the desired cadence. When the source is unchanged, the caller may repeat the last frame with a new increasing timestamp. Drain `receive` promptly. Forward each access unit, sequence, timestamp, keyframe flag and any `CodecConfig` through the existing authenticated media transport. Choose a bounded transport queue and discard stale raw frames before encoding.
4. On the controller, construct `Decoder` from the configuration accompanying the first IDR. Submit complete access units in order and drain decoded frames to the future renderer. Preserve session-relative timestamps and establish a local playback clock. The current decoder outputs CPU BGRA.
5. On a missing reference frame, reconnect or discontinuity, discard dependent units, reset the decoder and use the existing control channel to request an IDR. Retry compressed submissions on `Backpressure` while draining. If the receiver cannot catch up, wait for a fresh IDR.
6. On resolution changes, reconfigure the encoder and send the new configuration with its IDR. The decoder handles a changed configuration on an IDR. For bitrate changes and keyframe requests call the corresponding encoder methods. Handle restart failures and display removal explicitly.
7. On shutdown, stop capture, finish the encoder and drain with a deadline. Finish and drain the decoder on the controller. Drop sessions when cancellation requires immediate teardown.

The existing networking layer owns authentication, encryption, negotiation, congestion control and packetization. It must preserve access-unit boundaries and configuration, handle loss and enforce its own size limits. No transport is implemented in this crate.

## Licensing and distribution

Review the exact dependency and FFmpeg build licenses before distribution. FFmpeg is generally LGPL, with GPL obligations for builds that enable GPL components. libx264 is GPL and is commonly included in GPL FFmpeg builds. A separate executable does not remove distribution obligations. The Windows test build and the Linux test build included libx264. Record the build configuration and corresponding source obligations for any bundled binary.

H.264 can involve patent licensing obligations that vary by jurisdiction and distribution model. Obtain appropriate legal review. NVIDIA, Intel and AMD hardware runtimes and SDKs have their own terms. Windows system APIs and Linux driver components have platform-specific deployment requirements. Rust bindings and portal libraries have their own licenses, available in their package metadata and source repositories.

## References

* [DXGI Desktop Duplication](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/desktop-dup-api)
* [Windows Graphics Capture](https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/screen-capture)
* [Media Foundation hardware transforms](https://learn.microsoft.com/en-us/windows/win32/medfound/hardware-mfts)
* [NVIDIA Video Codec SDK](https://docs.nvidia.com/video-technologies/video-codec-sdk/)
* [Intel oneVPL](https://github.com/intel/libvpl) and [VA-API](https://github.com/intel/libva)
* [AMD AMF](https://github.com/GPUOpen-LibrariesAndSDKs/AMF)
* [ScreenCast portal API](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.ScreenCast.html) and [PipeWire](https://pipewire.org/)
* [ashpd](https://github.com/bilelmoussaoui/ashpd) and [x11rb](https://github.com/psychon/x11rb)
* [FFmpeg documentation](https://ffmpeg.org/ffmpeg-all.html) and [licensing guidance](https://ffmpeg.org/legal.html)

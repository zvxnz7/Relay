# Relay architecture

## Application

The Tauri 2 shell hosts a React and TypeScript interface. Routes are defined in
`src/lib/nav.ts` and loaded on demand. The shell shares session state through
React context. Commands in `src-tauri/src/commands/` return the stable
`{ kind, message }` error shape. The main window has a narrow CSP and
capabilities for its local APIs.

The Rust workspace separates identity and pairing, discovery, transport,
capture and codecs, rendering, input, clipboard and file access. The
`relay-agent` crate owns the foreground session lifecycle and management
protocol. The standalone agent also provides a headless Linux command.
Android and iOS controllers share `apps/mobile/core` through a C ABI. Native
interfaces own secure storage, hardware decoding, audio and platform pickers.
They operate in the foreground and cannot host a mobile desktop.

## Discovery and trust

The foreground Devices runtime browses and advertises mDNS services. Manual
addresses work across reachable networks and VPNs. Pairing uses QUIC with
TLS 1.3. Both users compare a code derived from the full identities and the
TLS exporter before accepting. Discovery records are untrusted hints.
The registry limits retained advertisements to 256 and removes stale entries.
An agent bound to loopback does not advertise. A listener bound to a specific
interface advertises only that address on that interface. Discovery workers
and daemons stop when their owning service is dropped.

Controller and agent identities and trust stores live in separate local
directories. Writes use atomic replacement and cross-process locking.
The pairing endpoint defaults to UDP 51820. The desktop endpoint defaults
to UDP 51821. A desktop session checks local trust and pins the expected
peer at both ends. Revocation is checked during active sessions.

## Desktop sessions

Desktop protocol versions 8 and 9 multiplex control, video, clipboard, file
data, system audio, library requests, transfer receipts and microphone audio
over separate QUIC streams. The host and controller independently enable each
optional capability. Copied files require receiver approval. The controller
selects version 8 by default or version 9 for explicitly requested gamepad
forwarding. The host accepts the offered version and requires separate gamepad
consent. Mobile controllers use version 8 and advertise H.264. Pairing
identities and saved trust are independent of the desktop version.

The controller advertises H.264, HEVC and AV1 decoder capabilities as a
bounded bitmask. For automatic and high-rate direct sessions the host tries
hardware H.264 first to reduce latency. Otherwise it checks advertised AV1
and HEVC hardware before falling back to H.264. Hardware probes use the
requested dimensions and rate. The viewer adds an H.264 access unit
delimiter on its local Annex B decoder pipe to avoid waiting for another
frame. Where FFmpeg supports video-only FLV output without metadata,
the H.264 host reads complete AVC tags as soon as the encoder emits them.
Minimal builds retain fragmented MP4. Both paths yield the same Annex B
access units. This does not change the wire format or replay history.
Each video packet identifies its codec and carries bounded configuration and
picture data. A codec change within a session is rejected. The foreground
path uses FFmpeg executables. The optional native codec and GPU engines
remain separate from that path.

Host streaming profiles set frame pacing, resolution-aware bitrate targets
and a priority weight. Hosted displays share an 80 Mbit/s target budget by
default. The target is redistributed as sessions start and stop and checked
every two seconds. Measured direct or relay latency also adjusts each
stream's target. Capture cadence drops to at most 60 or 30 FPS as bandwidth
falls. Automatic mode follows reported refresh up to 144 Hz on direct
displays up to 1080p. An unknown refresh defaults to 60 FPS in automatic
mode and 120 FPS in high refresh. Software encoding is paced at most at
60 FPS. Actual delivery depends on motion, network and hardware.

Windows waits for native flow events instead of sleeping between batches.
The control stream retains higher priority than video and transfers. During
an authenticated desktop session Windows requests a 1 ms timer period and
releases it when the session ends. This can increase power use. Matching
BGRA frames with no layers upload directly to the D3D11 back buffer. Scaled
and layered views still use the GPU blitter. Desktop capture and the bundled
FFmpeg process still exchange pixels via system memory. The Windows viewer
checks the DXGI frame latency handle before uploading. If busy, it keeps
one decoded frame and retries on wake or after 1 ms. New decoded frames
replace that pending frame. Compressed frames still enter the decoder in order.

Session diagnostics smooth local encode, decode and presentation submission
times separately. The synthetic timing test uses the same monotonic clock
on both sides of pinned QUIC loopback. Neither source measures hardware
input delay, display scanout or physical-network latency.

The controller opens a borderless native renderer on each assigned physical
display. One Windows input hook routes events by physical pointer position.
Quick connections query the host's authenticated screen catalog and assign a
free local display. The Windows input hook anchors the physical pointer while
forwarding relative movement. Ctrl+Alt+Page Up and Page Down select another
shared screen on the same local display.
Changing assignments releases held input before rebuilding the hook. The
emergency chord is Ctrl+Alt+Shift+F12. Configurable switching chords are
registered on Windows and apply to the assigned monitors.

Saved assignments resolve Windows monitor interface identities or Linux X11
output names against the current inventory. Missing or ambiguous identities
require a new selection. Optional keyboard mappings translate common letter
positions before sending input. Gamepad snapshots have their own consent,
bounded update rate and short output lease. A native virtual controller is
removed when the lease expires or the session ends.

A host can share multiple displays with one paired controller by using a
distinct UDP port per display. Clipboard and audio are each limited to one
shared display. Sharing and viewing cannot run together in the same process.
Linux hosts can capture X11 or create a private Xvfb terminal. The Linux
viewer is view-only because safe global input suppression is unavailable.
Wayland capture is not integrated into foreground sessions.

On a video stall, input lease expiry or a recognized transport interruption,
the session releases input and retries for up to 60 seconds. Each connection
pins the same peer and negotiates permissions again. User stops, emergency
release, trust revocation and protocol errors do not initiate recovery.
Interrupted transfers must be requested again.

Display layout changes also release input and start a fresh authenticated
session with the current geometry. Recovery resolves the original monitor
identity against the current inventory. Missing or ambiguous identities never
select a different display. X11 identities refer to connectors, which cannot
distinguish a replacement monitor on the same connector.

The common X11 BGRA capture path reuses its reply buffer. Decoded video retains
only the latest frame for presentation, while compressed packets remain ordered
and bounded.

Internet hosts persist a private iroh routing key per listening port alongside
their local identity. A ticket can recover the same host through the configured
relay after a restart. The inner TLS certificate remains pinned independently.
Legacy tickets from ephemeral routing keys need to be reissued once.

## Audio, files and clipboard

Windows system audio uses WASAPI loopback and CPAL output. Linux uses the
PulseAudio-compatible default sink monitor through `pactl`, `parec` and
`paplay`. Opus encodes bounded 20 ms stereo frames at 48 kHz. The receiver
adapts its jitter buffer and aligns system audio to the presented video clock.
The controller microphone uses a separate permission and stream. Only one
audio direction is enabled per shared display to reduce feedback risk.

Host users configure read-only library roots locally. Peers browse relative
paths and library IDs without receiving absolute host paths. Received files
land in Relay Inbox. Direct transfers retain verified checkpoints bound to
the peer and file hash. Library downloads restart after interruption.
Native drag-out is limited to library files downloaded by the current
process. Copied regular files require separate consent on both endpoints.
A bounded clipboard offer triggers a local paste dialog on the receiver before
it requests contents. Windows uses a cancellable native dialog and Linux uses
Zenity in a graphical session. An unavailable dialog declines the offer.
Native drops queue up to 16 regular files as one selection. When several
sessions can receive files, the user confirms the destination peer. The
backend checks the selected peer under the session lock. Sources are
validated before the first offer and transferred sequentially within the
receiver's 1 GiB and 64-file session limits.

## Management

The authenticated agent endpoint handles system metrics, process inspection,
interactive terminals and typed power and Linux service requests. Each
controller needs independent host-local grants. The monitor caches samples for
one second and reports CPU, memory, disks, networks and available sensors.
NVIDIA telemetry uses NVML and Linux AMD and Intel telemetry uses available
sysfs counters. Unsupported measurements remain unavailable. The UI keeps
60 samples for its charts and supports adjustable polling intervals.

Interactive terminals use native ConPTY or Unix PTYs through portable-pty.
Each tab has its own authenticated connection, bounded input and output,
terminal size and authorization checks. PowerShell, Command Prompt and Bash
are selected from a fixed host-supported list. The legacy line-oriented
request remains available for older controllers. Process termination checks
a creation token against a Windows process handle or Linux pidfd.

Power requests support locking and hibernation where the OS permits them.
Scheduled operations live in the foreground agent, are bounded, can be
cancelled by their owner and recheck trust and power permission at execution.
Schedules are lost when the agent stops. Wake-on-LAN is sent locally to a
user-configured address. Relay does not elevate privileges.

## Distribution

Tauri provides desktop packaging. Separate scripts package the Windows and
Linux agents. The Linux package includes disabled user and system systemd
units. Windows provides a restricted Service Control Manager host, with
registration left to an administrator. The desktop supports opt-in login
startup and tray operation. Opening the desktop starts the pairing listener unless
paused. The app restores only explicitly remembered display access. Screen sharing requires an initial authorization in
the logged-in session. No package changes firewall rules. See [INSTALLATION.md](INSTALLATION.md)
and [PLATFORMS.md](PLATFORMS.md) for deployment and platform limitations.

## Quality checks

Frontend checks use TypeScript, ESLint, Prettier and Vitest. Rust checks
use rustfmt, Clippy and workspace tests. Loopback QUIC and isolated Xvfb
tests cover several end-to-end paths. Physical display, GPU, audio and
power validation remain tracked in [REMAINING_TASKS.md](../REMAINING_TASKS.md).

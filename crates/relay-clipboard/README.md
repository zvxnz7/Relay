# Relay clipboard

Explicitly activated clipboard synchronization for Windows and Linux. The engine is independent of networking and application state. It uses `relay-files` manifests for file offers.

## Architecture and lifecycle

`SyncEngine` starts disabled. Configure direction, allowed formats, maximum payload size and compression. After user consent, activate it for a remote session or one manual exchange. Register authenticated peers with their negotiated capabilities. `local_change` returns per-peer updates. `receive` checks the authenticated origin, negotiated formats, sizes, hash, revision and conflict ordering before returning a snapshot. Equal revisions are ordered by device ID. Duplicate revisions and repeated content are suppressed. Disable the engine immediately when consent is withdrawn or the session ends.

`NativeClipboard` reads and writes Unicode text, HTML, RTF, straight-alpha RGBA images and local file references through clipboard-rs. `available` probes the formats offered by the current clipboard owner. `NativeMonitor` coalesces notifications into a bounded channel and stops its worker on drop. `NativeSession` combines the adapter and engine, polls notifications, applies received content and records the OS projection to suppress echoes. The host owns the session and must call `disable` when it ends. `NativeActivation::confirmed()` is a marker for consent already obtained by the host.

File references read from the local clipboard remain local paths. The host resolves them against authorized shares and prepares a `relay_files::transfer::PreparedTransfer` before calling `publish_file_offer`. Only the manifest crosses the control channel. On receipt, the host presents the offer and starts a transfer after explicit paste or approval. After verifying the downloaded files, the host can call `publish_downloaded_files` with their absolute local paths. The adapter does not implement Windows virtual-file COM providers or Wayland file promises. Downloads are deferred until the user accepts.

## Build and demo

Rust 1.88 or newer is required. Run from the repository root.

```sh
cargo test --locked --manifest-path crates/relay-clipboard/Cargo.toml --all-targets
cargo clippy --locked --manifest-path crates/relay-clipboard/Cargo.toml --all-targets -- -D warnings
cargo run --locked --manifest-path crates/relay-clipboard/Cargo.toml --bin relay-clipboard-demo
```

The default demo uses synthetic text and images entirely in memory. `--native-read` explicitly reads the OS clipboard without printing its contents. `--native-watch` observes change notifications for five seconds. `--native-write --confirm-clipboard-write` replaces the current OS clipboard with synthetic text. Use these flags after `--` in the `cargo run` command. On X11 the clipboard owner must remain alive to serve content unless a clipboard manager takes ownership.

The native tests use synthetic data in an isolated clipboard. On Linux, run
`sh scripts/test-clipboard-x11.sh` with Xvfb, xauth, OpenSSL and Cargo available.
The script creates a private X server with an authentication cookie and no TCP
listener. Run `sh scripts/test-clipboard-wayland.sh` with Sway and Cargo to
exercise a private, software-rendered Wayland compositor. Run
`sh scripts/test-clipboard-kwin.sh` with KWin Wayland, D-Bus and Cargo to check
the ext-only path in a private virtual session. On Windows, run the
following command outside a sandbox that blocks
window-station creation. The test uses a subprocess and a new noninteractive
window station without switching the user's desktop.

```sh
cargo test --locked -p relay-clipboard --lib native::tests::isolated_windows_native_clipboard -- --ignored --exact
```

These tests cover Unicode, rich formats, image alpha, file references, change
notifications and echo suppression. The Linux tests use native Wayland clients
with isolated compositors. Physical desktop behavior remains unverified.

## Rust usage

For a synthetic deferred file offer, run the following commands. The first
only receives a manifest. The second simulates explicit paste approval and
verifies the resulting files in temporary directories.

```sh
cargo run --locked -p relay-clipboard --example file_clipboard
cargo run --locked -p relay-clipboard --example file_clipboard -- --confirm-paste
```

On Linux, `sh scripts/test-clipboard-approval-x11.sh` tests the native paste
dialog on a private Xvfb display. It requires Xvfb, xauth, openssl, xdotool,
Zenity, Cargo and `timeout`. The script creates its own authenticated X server.
The Windows private dialog test is described in the Task 007 report.

```rust
use relay_clipboard::{Activation, Config, Direction, Format, Peer, SyncEngine};

let config = Config {
    direction: Direction::Both,
    formats: vec![Format::Text, Format::Html, Format::Image],
    max_bytes: 8 * 1024 * 1024,
    compression: true,
};
let mut engine = SyncEngine::new("local-device".into(), config)?;
// Set the peer after authenticating the connection and receiving its capabilities.
// The direction describes permitted operations from this endpoint's perspective.
// engine.set_peer(peer_id, Peer::from_capabilities(Direction::Both, capabilities))?;
engine.activate(Activation::RemoteSession)?;
// Pass native snapshots to local_change and send each returned update to its peer.
// Pass authenticated incoming updates to receive, then apply accepted snapshots.
engine.disable();
# Ok::<(), relay_clipboard::Error>(())
```

For native integration, construct `native::NativeSession::start(engine, excluded_format_names, NativeActivation::confirmed())` after consent. Call `poll` on a worker with a finite timeout. Send its updates through the authenticated control channel and handle local file references separately. The collecting API limits combined payloads to 64 MiB. For larger peer groups, use `poll_with` to deliver updates one at a time to a bounded host queue. `SyncEngine::local_change_with` offers the same interface without the native adapter. A delivery error leaves the change eligible for retry. Call `receive` with the connection identity, and present returned manifests for explicit paste. The host must route notifications only to opted-in peers and bound incoming messages before deserialization.

## Security and platform notes

Clipboard contents are never logged or persisted by this crate. Avoid logging serialized updates in the host. Payloads have a hard 16 MiB limit, decompression is bounded, and native reads exclude known clipboard-history and password-manager markers plus caller-configured native format names. Marker support varies by clipboard owner. Treat all received HTML, RTF, image data and file names as untrusted. Render rich content only in a suitably isolated context. Native libraries may allocate while decoding an image before this crate checks its dimensions.

Windows uses the clipboard-rs Win32 adapter and native change notifications. The adapter removes the exact HTML wrapper generated by clipboard-rs when reading fragments. Linux supports X11 selection ownership and XFixes notifications. When the Wayland adapter is available, the monitor subscribes to standard ext or wlr data-control selection events without reading clipboard payloads. This also detects image changes with unchanged MIME types. The clipboard adapter can fall back to X11 when Wayland initialization fails. Compositors may restrict data-control access. Native RTF, multiple simultaneous formats and image fidelity depend on the platform and clipboard owner. Capability flags indicate adapter support, not a guarantee of the current desktop's behavior.

Private Windows, Xvfb and headless Sway tests cover text, HTML, RTF, image
alpha, file references and echo suppression. The Sway test also checks repeated
image-only changes. A private KWin 6.7.4 session verified ext-only data control.
Physical desktop behavior remains unverified.

The clipboard-rs and Wayland client/protocol dependencies are MIT licensed.
Rustix offers Apache or MIT terms. Bincode is MIT, image and flate2 offer
permissive licenses, and BLAKE3 offers CC0 or Apache terms. Review transitive
licenses for distribution. No macOS backend is supported.

## Integration requirements

Exchange capabilities and updates over the host's authenticated, reliable control channel. Bind `peer` to the authenticated connection and cap message sizes before decoding. Respect direction and consent locally. Never forward a remote file path as an OS file reference. Retain prepared offers only as long as needed for approved transfers. The frontend supplies consent, sensitive-format exclusions, paste confirmation and session shutdown. See `relay-files/README.md` for scoped access and transfer lifecycle.

# Relay files

Capability-scoped filesystem access and streaming transfers for Windows and Linux. This crate has no network listener, authentication implementation or application state.

## Security model

Create shares from trusted local configuration with Shares::add. Each share starts with no grants. Grant an authenticated device only the operations it needs. Keep device identities from the authenticated transport, never derive them from IP addresses or request fields. Revoke a grant to deny subsequent operations and chunks. In-flight filesystem calls may finish before revocation is observed.

Remote paths use RelPath, which rejects absolute paths, traversal, backslashes, alternate streams, Windows device names and reserved staging names. Directory handles are opened one component at a time without following links. Windows handles are checked for reparse attributes. File reads use no-follow opens. The root is opened once using ambient authority during local configuration. Cap-std 4.0.3 or later is required for its confinement fix.

Local filesystem administrators and processes able to rewrite a share are trusted. Hard links and mounted filesystems can expose data already linked into a share. Configure roots accordingly. Avoid sharing sensitive trees or directories writable by untrusted local users. Windows junction and symlink tests exercise the handle checks. Root disk-space checks are estimates, especially for nested mounts and concurrent transfers.

Operations use the running user's OS permissions. A delete requires both a delete grant and local confirmation. Overwrite requires a delete grant and a separate local confirmation. Never construct these confirmations from a remote message. Rename uses a no-replace OS operation. Cross-filesystem renames and filesystems without the needed primitive fail safely.

## Architecture

`AuthorizedShare::watch` provides coalesced, nonrecursive root invalidations.
`ShareWatch::next` reports native watcher failures and checks the current grant
before and after waiting. Recreate the watch after an error and refresh the
listing after an invalidation. Revoking a grant denies subsequent reads.
Library handles retain the persisted share ID and recheck the locally stored
library identity and root on each operation. Removing a library denies later
reads through existing handles and transfers. In-flight filesystem calls may
finish before revocation is observed.

- scope provides explicit shares, device grants, local root discovery, paginated listings, metadata, creation, rename, deletion and root change notifications. Remote root listings expose granted shares only.
- transfer builds a bounded manifest and hashes source files, reads chunks on demand after explicit acceptance, and writes to unique private partial files. Chunks and final contents are verified with BLAKE3. Finalization uses a no-replace rename, or replacement only with local approval.
- A checkpoint records the local staging identifier, offset and prefix hash. Persist checkpoints and manifests in protected application state if restart recovery is needed. Resume copies the verified prefix into a fresh staging file, so a pre-existing hard link is never opened for writing. Extra bytes after a checkpoint are discarded. Keep local staging identifiers out of remote messages.
- manager provides bounded queued and active jobs, per-device limits, priority aging, round-robin device selection, cooperative bandwidth credits and progress estimates. Schedule blocking filesystem work on bounded workers. The host must give input and video priority over bulk traffic.
- transport defines requests, responses, offers, acknowledgements, progress, pause, cancellation, resume and errors. Its bounded local channel demonstrates backpressure. DropOffer describes a frontend drop target and requires explicit acceptance.

## Build and demo

Rust 1.88 or newer is required. Commands run from the repository root.

```sh
cargo test --locked --manifest-path crates/relay-files/Cargo.toml --all-targets
cargo clippy --locked --manifest-path crates/relay-files/Cargo.toml --all-targets -- -D warnings
cargo run --release --locked --manifest-path crates/relay-files/Cargo.toml --bin relay-files-demo
cargo run --release --locked --manifest-path crates/relay-files/Cargo.toml --bin relay-files-demo -- --bench --small-files 1000 --jobs 4
cargo run --release --locked --manifest-path crates/relay-files/Cargo.toml --bin relay-files-demo -- --bench --mib 100 --files 4 --jobs 4 --random --profile-integrity
cargo run --release --locked --manifest-path crates/relay-files/Cargo.toml --bin relay-files-demo -- --bench --mib 1024 --resume
```

The demo creates and removes a fresh temporary directory. It checks free space first. The default demonstration shows a scoped listing, denied access, corrupt-chunk rejection, cancellation, checkpoint recovery and transfer progress. Options include --compress, --random, --resume, --files, --jobs and --profile-integrity. Compression is optional per chunk and skips common compressed extensions and high-entropy samples. Local throughput includes verification and filesystem I/O. It is not a network measurement. Large benchmarks use roughly twice the test data size in disk space.

The opt-in sparse-file test exercises a real read beyond 4 GiB without allocating that much disk space.

```sh
cargo test --locked --release -p relay-files --test engine sparse_file_reads_beyond_four_gib -- --ignored --exact
```

Windows requires a filesystem that supports sparse files. The test stops before extending the file if Windows cannot mark it sparse.

An optional native drag-out demonstration opens a host window with a synthetic
temporary file. Drag from the window into a file manager. Close the window to
remove the source. It never accepts a user-supplied path.

```sh
cargo run --locked -p relay-files --features native-drag-demo --example native-drag -- --confirm-drag
```

The example uses GTK on Linux and Tao on Windows with the `drag` library.
Physical drag-and-drop still requires interactive validation. The feature adds
desktop dependencies only when enabled. A future host can map drops to
`DropOffer` and request local approval before starting a transfer.

The standalone panel host demonstrates native drops between a local panel and
two simulated remote panels. It accepts only synthetic files in its temporary
directories. Start it with explicit activation.

```sh
cargo run --locked -p relay-files --features native-drag-demo --example native-panels -- --confirm-drag
```

`AcceptedDrop::accept` checks the authenticated source, destination device and
share, per-device write grant, and local approval before constructing the
receiver. A real host must authenticate the peer, obtain the local decision,
and send chunks over its existing transport. `bridge` is an in-process helper
for demonstrations and tests. The main Tauri application is unchanged.

For controller-mediated remote-to-remote transfers, use
`AcceptedDrop::accept_relayed` with a `RelayContext` containing the authenticated
controller identity and the destination's local `RelayPermission`. The
controller must authenticate the source and verify its manifest before forwarding.
The destination authorizes the controller's share grant and displays the source
as a controller assertion when requesting local approval. Never accept relay
permission or user approval from a peer message.

On Linux, `sh scripts/test-native-panels-x11.sh` exercises a native drag on a
private Xvfb display. It requires Xvfb, xauth, xdotool, OpenSSL and Python 3.
Run `sh scripts/test-native-panels-wayland.sh` to exercise GTK dragging on a
private headless Sway compositor. It requires Sway, swaymsg, D-Bus, Python 3,
and the GTK development libraries used by the native example. The script
creates its own compositor and uses an opt-in virtual pointer restricted to
its private runtime directory. It never uses the physical desktop.
On Windows, the default example tests exercise shell HDROP parsing with
synthetic data. The panel host also registers an OLE `IDropTarget` for the
`DoDragDrop` source. Both paths accept copies only.

```sh
cargo test --locked -p relay-files --features native-drag-demo --example native-panels
```

To exercise the Windows subclass and event delivery in a private noninteractive
window station, run the opt-in test outside sandboxes that block station creation.
It sends a synthetic shell drop and never switches the physical desktop.

```sh
cargo test --locked -p relay-files --features native-drag-demo --example native-panels panels::windows::tests::isolated_native_drop_target -- --ignored --exact
cargo test --locked -p relay-files --features native-drag-demo --example native-panels panels::ole::tests::isolated_ole_drop_target -- --ignored --exact
```

The OLE test uses a real Shell data object and calls the registered target's
callbacks in the private station. It verifies copy negotiation, panel routing
and Unicode paths. It does not exercise a physical drag gesture.

## Rust usage

```rust
use relay_files::{RelPath, scope::{Permissions, Shares}};
use relay_files::transfer::{Accepted, PreparedTransfer};
use std::path::Path;

let shares = Shares::default();
let id = shares.add("Documents".into(), Path::new("/approved/documents"), true)?;
shares.grant(id, "authenticated-device".into(), Permissions { read: true, ..Default::default() })?;
let share = shares.open(id, "authenticated-device")?;
let page = share.list(&RelPath::root(), Default::default())?;
// After the user selects a file, prepare an offer. Send its manifest only.
let offer = PreparedTransfer::prepare(share, "local-device".into(), &[RelPath::new("report.txt")?])?;
// Only after the receiving user accepts the transfer:
let accepted = Accepted::confirm(offer.manifest.id);
let chunk = offer.read_chunk(0, 0, 256 * 1024, &accepted)?;
# Ok::<(), relay_files::Error>(())
```

Receiver::with_limits validates the manifest and disk budget. Create directories, call start_file, feed ordered chunks, then finish. On interruption, checkpoint or pause and store the checkpoint locally. Resume with start_file and the checkpoint. Cancel removes the partial file. A dropped or failed transfer may leave a reserved partial file for recovery. Use verify_existing after a restart to confirm already finalized files. Copy and rename require the relevant grants. Directory copy uses the same verified transfer path.

## Transport integration

Authenticate before dispatching any request. Bind the connection identity to a locally opened share and call execute with locally determined approvals. Deliver `Message::DropOffer`, offers, acceptance, rejection, configuration, cancellation, resume and completion reliably and in order. Chunk streams require ordered offsets per file or a bounded reordering layer. Enforce frame sizes before deserialization. Never trust a peer-supplied path, size, hash, permission or confirmation. Apply bounded queues and the manager's credits before reading or sending chunks. A final acknowledgement follows successful integrity verification.

## Limitations and dependencies

Listings sort up to 100,000 entries in memory and return at most 256 per page. Root watches are nonrecursive invalidations. Cross-volume moves fail. Destination directories may be merged; files never overwrite by default. Windows UNC roots work when explicitly configured and permitted by the OS. Filesystem semantics vary on network mounts. Production drag-and-drop requires a future window/frontend adapter.

Cap-std and cap-fs-ext use Apache-2.0 with LLVM exception, Apache-2.0 or MIT. BLAKE3 offers CC0 or Apache terms. Notify uses CC0. Fs2, flate2, rustix and windows-sys use permissive MIT/Apache terms. Sysinfo uses MIT. Review transitive licenses for distribution.

## Measurements

See [Windows measurements](benchmarks/windows.md) and [Ubuntu measurements](benchmarks/linux.md) for measured local results and conditions.

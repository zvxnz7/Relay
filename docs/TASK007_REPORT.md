# Task 007 completion report

## Scope and implementation

The unified repository already contained the standalone clipboard and file
engines from the media worktree. This pass validated those engines, corrected
native clipboard behavior and expanded the transfer demonstrations. The main
Tauri frontend and networking protocol were left unchanged.

The clipboard engine supports explicit activation, negotiated formats and
directions, bounded payloads, content hashes, revision conflict resolution and
echo suppression. Native adapters support Unicode, rich text, HTML, images and
local file references where the desktop permits them. File references become
authorized transfer offers rather than remote filesystem paths.

The file engine provides scoped shares and grants, paginated browsing,
metadata and file operations, bounded streaming, integrity verification,
collision policies, cancellation and checkpoint recovery. Its scheduler
provides concurrency and bandwidth controls. Transport messages and bounded
in-process channels remain independent of networking.

## Files and decisions

The implementation changes cover `crates/relay-clipboard/src/native.rs`,
`wayland_monitor.rs`, `lib.rs`, the clipboard manifest and both private-display
test scripts. The new Wayland monitor listens for ext or wlr data-control
selection events without reading clipboard payloads. Windows HTML reads remove
the exact wrapper introduced by the native adapter.

The file crate adds a sparse-file test, a richer recovery demo and an opt-in
native drag-out example with a bundled icon. The manifests and `Cargo.lock`
include the needed Wayland protocol bindings, platform test bindings and optional
GTK, Tao and drag dependencies. The example creates only a temporary synthetic
file. The crate READMEs describe interfaces, licensing and integration.

`docs/DECISIONS.md` records the Wayland decision. `PROGRESS.md`, `TASKS.md` and
`REMAINING_TASKS.md` record the validation and remaining work. Local benchmark
details are in the file crate's Windows and Linux benchmark documents.

## Verification

| Environment            | Result                                                                                                                                                                                                              |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Windows                | Workspace check and Clippy passed. Workspace tests passed with 146 passing and 9 ignored. Private noninteractive window-station clipboard test and the sparse-file test passed separately.                          |
| Windows frontend       | Formatting, type checking, lint, production build and 21 Vitest tests passed.                                                                                                                                       |
| Drag examples          | Windows compilation and Clippy passed. A synthetic Windows shell HDROP test verified Unicode and file-count limits. Linux native linking and private Xvfb dragging passed. Physical dragging remains unverified.    |
| Ubuntu                 | The clipboard, files, media, input and rendering suites passed with 54 passing and 12 ignored. Clipboard/files Clippy passed.                                                                                       |
| Private Linux displays | Three Xvfb and four headless Sway clipboard tests passed. The Sway tests include repeated image changes with unchanged MIME types. XTest input, XDamage and software codec round-trip regression tests also passed. |
| Large offsets          | Windows and Linux both read a real sparse file beyond 4 GiB.                                                                                                                                                        |

The native clipboard tests use synthetic data and isolated displays or a private
Windows window station. They do not establish physical desktop behavior.
A private KWin 6.7.4 session verified ext-only Wayland clipboard notifications.
Physical dragging remains unverified.

## Measured performance

These are single-run local filesystem measurements with verification enabled.
They include cache and storage effects and do not measure network throughput.

| Workload                         |     Windows |      Ubuntu |
| -------------------------------- | ----------: | ----------: |
| 1,000 small files                |     2.291 s |     1.395 s |
| 3,000 small files                |    11.931 s |     4.155 s |
| 100 MiB pseudo-random            | 951.01 MB/s | 839.01 MB/s |
| 100 MiB compressible with resume | 523.42 MB/s | 545.66 MB/s |
| 1 GiB compressible with resume   |  55.72 MB/s | 514.50 MB/s |

Ubuntu also completed a 2 GiB run at 227.31 MB/s. The benchmark documents include
CPU, peak memory, compression, hashing, cancellation and resume timings.
The Gigabit Ethernet objective remains unmeasured over a network.

## Security and integration

Shares require local configuration and per-device grants. Paths are confined
using directory handles and no-follow checks. Receivers verify chunks and final
hashes, stage incomplete data separately and require explicit overwrite approval.
Clipboard synchronization requires activation, bounds payloads and avoids
persisting clipboard contents. Native file references stay local until the host
creates an authorized offer.

Bind each request to an authenticated peer, bound frames before decoding and
prioritize input and video over bulk transfers. Present offers for acceptance,
retain checkpoints in protected local state and publish only verified downloads.
The existing agent already uses `NativeSession`. The standalone panel host maps
native drops to `DropOffer` and obtains local approval before transfer. Production
panel integration remains outside Task 007's frontend boundary.

## Limitations

Physical Windows and Linux clipboard behavior and native dragging remain
unverified. Private virtual displays cover ext-only Wayland notifications and
Linux native panel dragging. Clipboard file promises and Windows
virtual-file COM providers are not implemented. Native format fidelity depends
on the clipboard owner. Local users able to modify a share are trusted, and
filesystem semantics vary on network mounts. The standalone panel host uses
simulated devices. Production remote-panel integration remains future work.

## Commits

The earlier unified history contains `f926294` for the file engine, `e4d629c`
for the clipboard engine and `6aea095` for their documentation. This validation
adds `36cb35d` for native monitoring and the drag example, followed by
`c136432` for sparse-file testing and the recovery demo.

## Standalone native panel integration

The follow-up adds `AcceptedDrop` to bind a locally approved offer to its
authenticated source, destination device and writable share. It reuses the
verified transfer receiver. `bridge` connects independently authorized endpoints
in one process for demonstrations. The standalone `native-panels` host offers
native drag targets for local and simulated remote panels. It only accepts
synthetic files in its temporary directories and requests confirmation before
copying. The main Tauri application and networking remain unchanged.

Windows compilation and Clippy cover the native example. Linux native linking,
Clippy and the new drop tests passed. A private Xvfb test completed a native
drag, confirmation and verified copy. Physical desktop behavior remains
unverified because validation was restricted to isolated displays. The
`test-clipboard-kwin.sh` script checks that a compositor advertises ext data
control without wlr before running the native clipboard tests. A disposable
KWin 6.7.4 virtual session passed the registry assertion and all four native
clipboard tests. Windows workspace checks, Clippy and tests passed, as did
frontend formatting, type checking, lint, build and 21 tests.

The Windows example also passes a synthetic HDROP test through the actual shell
query APIs. It checks international names and rejects excessive file counts
without accessing the clipboard or physical desktop. This test does not cover
interactive OLE dragging. A private window-station test also sends a synthetic
`WM_DROPFILES` to the hidden native window and verifies panel event delivery.

Controller-mediated remote-to-remote offers now use `Message::DropOffer` and
`AcceptedDrop::accept_relayed`. The receiving endpoint checks a local relay
permission, the authenticated controller's share grant and local approval.
The source identity in a forwarded offer is asserted by the controller, which
must authenticate the source and verify the manifest. Windows and Linux tests
exercise the authorized path and denied permissions and approvals.

The private headless Sway test also passed a native GTK Wayland drag, local
confirmation and verified copy. Its virtual pointer is restricted to the test
runtime directory and is never enabled in the application.

## Files and follow-up validation

The current Task 007 crate and test inventory, relative to the pre-task tree,
is listed below. The unified workspace also contains later desktop integration
changes, including `crates/relay-agent/src/desktop/libraries.rs`,
`exchange.rs`, `resumable.rs`, `mod.rs`, `wire.rs` and the Tauri file page.
Those changes were retained during this task.

- `crates/relay-clipboard/` contains `.gitignore`, `Cargo.toml`, `README.md`,
  `src/lib.rs`, `src/native.rs`, `src/wayland_monitor.rs` and `src/bin/demo.rs`.
- `crates/relay-files/` contains `.gitignore`, `Cargo.toml`, `README.md`,
  `src/lib.rs`, `src/scope.rs`, `src/transfer.rs`, `src/manager.rs`,
  `src/transport.rs`, `src/drops.rs`, `src/libraries.rs` and `src/bin/demo.rs`.
- The file crate also contains `tests/engine.rs`, `tests/drops.rs`,
  `benchmarks/windows.md`, `benchmarks/linux.md`, `examples/native_drag.rs`,
  `examples/native_panels.rs`, `examples/wayland_test_pointer.rs`,
  `examples/drag-icon.png` and `examples/panels/{mod,linux,windows}.rs`.
- The root `Cargo.lock`, `PROGRESS.md`, `TASKS.md`, `REMAINING_TASKS.md` and this
  report were updated. The isolated test scripts are
  `scripts/test-clipboard-{x11,wayland,kwin}.sh` and
  `scripts/test-native-panels-{x11,wayland}.sh`.

The filesystem watch now retains native watcher errors even when its bounded
notification queue is full. It checks the current grant again after waiting.
Windows and Linux file-crate tests and Clippy passed with regression tests for
error delivery, invalidations and revoked access. Linux tests ran in a fresh
temporary build directory on the authorized server. Physical desktop validation
remains unverified under the isolated-display restriction.

Task commits include `f926294`, `e4d629c`, `36cb35d`, `c136432`, `f5eccc2`,
`c23fa23`, `6433bbd`, `89176f2`, `42ee568`, `376de15` and `8487ee6`.

## Receiver paste approval

The desktop host now requests local paste confirmation before it asks the peer
for clipboard file contents. Both endpoints still need their file and clipboard
grants. A declined or unavailable dialog sends a rejection without requesting
chunks. The first file name and size are shown with the batch count and peer
identifier. Offers are validated and bounded before prompting. A single approval
covers the ordered batch of up to 16 files.

Windows uses a cancellable native message box. Linux uses Zenity and declines
when no graphical session or dialog is available. Both time out after two
minutes. The existing authenticated session carries the offers and chunks.
The Tauri frontend remains unchanged.
Desktop protocol version 5 rejects older peers that lack the approval step.
Both endpoints must be updated for a desktop session.

An isolated Windows window station exercised approval, rejection and cancellation.
Private Xvfb with Zenity exercised approval and rejection on Ubuntu. The agent
also tests that a declined offer sends no chunks and that invalid batch ordering
is rejected. The synthetic `file_clipboard` example demonstrates deferred
retrieval and verified paste without accessing the system clipboard. Physical
desktop behavior remains unverified.

Run the Windows private-dialog test with
`cargo test --locked -p relay-agent --features desktop --lib desktop::clipboard_approval::tests::isolated_native_confirmation -- --ignored --exact`.
Run `sh scripts/test-clipboard-approval-x11.sh` on Linux with Xvfb, xauth,
openssl, xdotool, Zenity and Cargo. These tests require permission to create
isolated windows and do not interact with the physical desktop.

Final Windows workspace validation passed 157 tests with 10 ignored.
Formatting, workspace check, Clippy and the separate private dialog test
passed. The Linux desktop agent passed 25 tests with five ignored, and its
Clippy check passed. The private Xvfb dialog tests passed for both answers.
A private Xvfb desktop session also streamed video, reconnected and stopped
cleanly with protocol version 5. The frontend build, type check, lint,
formatting and 21 tests passed. Physical desktop validation remains open.

## Open library handle revocation

Library shares now retain their persisted IDs and recheck the local library
configuration on operations through existing handles. Removing a library denies
later reads and chunks. In-flight operations may finish before revocation is
observed. Regression tests cover removal from a separate store instance.
Windows workspace tests passed with 159 passing and 10 ignored. Linux file
tests passed with 21 passing and one ignored, and the desktop agent passed 25
tests with five ignored. Both platforms passed Clippy. The regression tests
also cover changed roots and invalid local configuration.

## Native panel drop interoperability

The Windows panel now registers an OLE drop target for the OLE drag source.
It accepts copy operations and routes file paths to the panel under the drop
point. The legacy shell drop handler remains available. The demonstration
rejects unrelated and traversal paths before attempting filesystem resolution.

Private Windows station tests passed for the shell handler and OLE callbacks.
The OLE test used a real Shell data object and checked copy negotiation and
panel routing. Windows physical gestures remain unverified. On Ubuntu, the
native example passed tests and Clippy, and a private Xvfb drag completed a
confirmed copy with matching contents.

Final Windows workspace validation passed 159 tests with 10 ignored.
Formatting, compilation, Clippy, frontend type checking, lint, build and
frontend tests passed. The two opt-in Windows native drop tests also passed.
The new Windows adapter is in `crates/relay-files/examples/panels/ole.rs`.

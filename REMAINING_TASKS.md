# Relay — Task 007: Clipboard synchronization and file transfer engine

Continue development in your existing worktree:

- Worktree: C:\Projects\Relay-media
- Branch: feature/relay-media

Review your previous commits, existing crates, documentation and outstanding limitations.

Your next responsibility is to implement native cross-platform clipboard synchronization, remote filesystem access and a high-performance file transfer engine.

You have permission to execute commands, install project-level dependencies, implement functionality, compile, test, benchmark and commit changes.

Do not wait for me to execute commands.

## 1. Development boundaries

Reuse your existing worktree and branch.

Create modular Rust crates:

- crates/relay-clipboard/
- crates/relay-files/

Reuse existing abstractions where appropriate.

Do not modify Qwen's active worktree, implement competing networking functionality, modify the main Tauri frontend, merge or push.

All communication interfaces must remain transport-independent and suitable for integration with Qwen's authenticated networking layer.

Support Windows and Linux. Do not implement macOS support.

## 2. Native clipboard integration

Implement native clipboard reading, writing and change detection.

Support:

- Plain Unicode text.
- Rich text and HTML where supported.
- Images.
- File references.
- Multiple clipboard representations.
- Clipboard change notifications.
- Clipboard capability detection.

Use event-driven clipboard monitoring where possible rather than frequent polling.

Preserve Unicode characters, formatting and image transparency.

Support Polish and international text.

Evaluate appropriate Windows clipboard APIs, X11 clipboard selection APIs and Wayland clipboard mechanisms.

Clearly document platform limitations.

## 3. Clipboard synchronization

Implement a transport-independent synchronization engine.

Requirements:

- Bidirectional clipboard synchronization.
- Multiple connected devices.
- Configurable synchronization direction.
- Content hashing.
- Duplicate detection.
- Origin device identifiers.
- Feedback-loop prevention.
- Conflict handling.
- Clipboard size limits.
- Optional compression.
- Configurable supported content types.
- Explicit session activation.
- Clean session shutdown.

Copying content on one device must not create an infinite synchronization loop between devices.

Support automatic synchronization during active remote desktop sessions and future manually triggered synchronization outside those sessions.

Clipboard synchronization must be disabled until explicitly enabled by the user.

Do not persist clipboard contents or include them in logs.

Provide mechanisms for excluding sensitive clipboard formats and disabling synchronization immediately.

## 4. File clipboard support

Support copying files on one computer and pasting them on another.

Do not simply synchronize local filesystem paths that are inaccessible on the receiving computer.

Design a file clipboard representation containing:

- Transfer identifiers.
- File names.
- Relative paths.
- File sizes.
- Directory structure.
- Available metadata.
- Source device identifiers.

Integrate this representation with the file transfer engine.

Investigate Windows virtual file clipboard formats and Linux equivalents.

Support deferred file retrieval where practical.

Require explicit paste or transfer initiation before retrieving file contents.

## 5. Remote filesystem engine

Implement reusable filesystem operations suitable for Relay's future remote file explorer.

Support:

- Listing available drives and filesystem roots.
- Directory enumeration.
- File metadata.
- File sizes and timestamps.
- Directory creation.
- File and directory renaming.
- Copying and moving.
- File deletion with explicit authorization.
- Pagination for large directories.
- Sorting and filtering.
- Hidden file handling.
- Structured error reporting.

Handle Windows drive letters, UNC paths, Linux paths, Unicode filenames and platform-specific filename restrictions.

Use the permissions of the running user.

Implement configurable filesystem access scopes.

Prevent path traversal, unauthorized access through symbolic links, junctions and reparse points, and accidental access outside configured roots.

Account for filesystem race conditions when enforcing access restrictions.

Do not expose filesystem operations through an unauthenticated service.

## 6. High-performance file transfer engine

Implement a transport-independent streaming file transfer engine.

Support:

- Individual files.
- Multiple files.
- Entire directories.
- Bidirectional transfers.
- Large files exceeding 4 GB.
- Concurrent transfers.
- Configurable concurrency.
- Bounded memory usage.
- Configurable chunk sizes.
- Progress reporting.
- Transfer speed.
- Estimated remaining time.
- Cancellation.
- Pause and resume.
- Recovery after interrupted transfers.
- Integrity verification.
- Configurable bandwidth limits.

Use asynchronous or appropriately scheduled filesystem I/O.

Do not load entire large files into memory.

Avoid unnecessary copying and allocations.

Evaluate adaptive chunk sizes and optional compression.

Avoid wasting CPU compressing already compressed file formats.

## 7. Transfer reliability and integrity

Implement:

- Unique transfer identifiers.
- File manifests.
- Chunk offsets.
- Transfer state tracking.
- Content integrity verification.
- Resume checkpoints.
- Partial file handling.
- Atomic finalization where supported.
- Disk space checks.
- Destination collision handling.
- Structured failure recovery.

Support configurable conflict policies:

- Ask the user.
- Skip.
- Rename.
- Overwrite after explicit authorization.

Never silently overwrite existing files by default.

Incomplete transfers must not appear as successfully completed files.

Handle interrupted transfers without corrupting existing destination files.

Protect against malicious manifests, invalid chunk offsets, excessive allocations and unexpected file sizes.

## 8. Transfer scheduling

Implement a reusable transfer manager.

Support:

- Queued transfers.
- Active transfers.
- Completed transfers.
- Failed transfers.
- Paused transfers.
- Cancelled transfers.
- Transfer prioritization.
- Per-device concurrency limits.
- Global bandwidth limits.
- Fair scheduling.

Design the scheduler so large file transfers do not negatively affect remote desktop responsiveness.

The future networking integration must be able to prioritize input events and interactive video traffic above bulk file transfers.

Do not implement the actual networking scheduler.

## 9. Shared folders

Implement foundations for explicitly configured shared folders.

Support:

- Read-only shares.
- Read-write shares.
- Per-device authorization interfaces.
- Configurable directory roots.
- Share identifiers.
- Access revocation.
- Share enumeration.
- Filesystem change notifications where practical.

Do not implement automatic bidirectional folder synchronization yet.

Do not expose the entire filesystem by default.

All access must be constrained to explicitly authorized locations and operations.

## 10. Drag-and-drop integration foundations

Design reusable interfaces for future drag-and-drop transfers between:

- Local file explorer and remote desktop.
- Remote desktop and local file explorer.
- Relay's local and remote file explorer panels.
- Different connected remote devices.

Implement platform-specific drag-and-drop support where it can be safely demonstrated independently.

Do not modify the main Tauri application.

Document which parts require future frontend integration.

## 11. Transport-independent interfaces

Define clear interfaces for integration with Qwen's authenticated transport.

Support:

- Clipboard update messages.
- Clipboard capability negotiation.
- Filesystem requests and responses.
- Transfer offers.
- Transfer acceptance and rejection.
- File manifests.
- Chunk streams.
- Progress events.
- Cancellation.
- Resume negotiation.
- Completion acknowledgements.
- Structured errors.

Use bounded in-process channels or mock transports for testing.

Do not implement sockets, authentication, pairing or a separate networking protocol.

Document reliability, ordering, flow control and authorization requirements for each message category.

## 12. Security

Treat clipboard contents, filenames, file manifests and filesystem requests as untrusted input.

Implement protections against:

- Path traversal.
- Symbolic link and junction escapes.
- Unauthorized filesystem operations.
- Unexpected file overwrites.
- Clipboard feedback loops.
- Excessive memory allocation.
- Oversized clipboard payloads.
- Malformed transfer metadata.
- Disk exhaustion.
- Resource exhaustion through excessive concurrent transfers.

Do not automatically execute transferred files.

Do not persist sensitive clipboard contents.

Require authorization checks at the receiving endpoint, not merely in the controller UI.

## 13. Standalone demonstration

Create runnable demonstrations for:

- Clipboard text synchronization.
- Image clipboard synchronization.
- Clipboard feedback-loop prevention.
- Remote-style directory browsing using a simulated endpoint.
- File and directory transfers.
- Transfer progress.
- Cancellation.
- Pause and resume.
- Interrupted transfer recovery.
- Integrity verification.
- Shared folder access restrictions.

Use temporary directories and synthetic clipboard data for automated tests.

Do not unexpectedly replace the user's actual clipboard or modify unrelated files.

Real clipboard demonstrations must require explicit activation.

## 14. Performance benchmarks

Benchmark local transfer engine throughput using reproducible test data.

Test:

- Small files.
- Thousands of small files.
- 100 MB files.
- 1 GB files.
- Larger files where available disk space permits.
- Compressible and incompressible data.
- Concurrent transfers.
- Interrupted and resumed transfers.

Measure:

- Throughput.
- CPU usage.
- Peak memory.
- Integrity verification overhead.
- Compression overhead.
- Cancellation responsiveness.
- Resume overhead.

The eventual objective is to approach practical Gigabit Ethernet throughput, approximately 100–115 MB/s under suitable conditions.

Local benchmarks must not be presented as measured network throughput.

Avoid excessive disk usage and interference with Qwen's ongoing development.

## 15. Windows and Linux validation

Run available Windows and Linux builds and tests.

Clearly distinguish:

- Implemented functionality.
- Compilation verification.
- Windows live testing.
- WSL or Xvfb testing.
- Native Linux desktop validation.
- Native Wayland validation.

Document unsupported clipboard formats and platform-specific limitations.

Do not claim functionality has been verified unless it actually has.

## 16. Automated testing

Add comprehensive tests covering:

- Clipboard representations.
- Unicode text.
- Clipboard deduplication.
- Feedback-loop prevention.
- Clipboard conflicts.
- File manifests.
- Directory enumeration.
- Large file offsets.
- Chunk integrity.
- Transfer cancellation.
- Transfer resumption.
- Interrupted transfers.
- File collisions.
- Atomic finalization.
- Access restrictions.
- Path traversal.
- Symbolic link escapes.
- Malformed messages.
- Queue backpressure.
- Memory limits.
- Concurrent transfers.

Run formatting, Clippy, compilation and automated tests.

Run relevant regression tests for existing media, input and rendering crates.

Fix regressions introduced by your changes.

## 17. Documentation and completion

Document both new crates, including:

- Architecture.
- Public interfaces.
- Dependencies and licensing.
- Platform support.
- Security model.
- Transfer lifecycle.
- Clipboard synchronization lifecycle.
- Build commands.
- Demonstration commands.
- Actual benchmark results.
- Known limitations.
- Future networking integration.
- Future frontend integration.

Provide practical Rust usage examples.

Commit the completed work to your existing feature/relay-media branch.

Keep clipboard and file transfer changes in logically separate commits where practical.

Do not merge or push.

Provide a detailed completion report containing:

1. Implemented functionality.
2. Files created and modified.
3. Architectural decisions.
4. Actual build and test results.
5. Actual performance measurements.
6. Windows support status.
7. Linux support status.
8. Security protections and verification.
9. Remaining limitations.
10. Recommended integration steps.
11. Git commit hashes.

Prioritize working functionality, security and measured performance over unnecessary abstraction.

Do not stop after producing a plan.

Begin implementation immediately.

## Task 007 verification status

- [x] Review the existing merged clipboard and file engines against this task.
- [x] Verify private Windows, Xvfb and headless Sway clipboard round trips,
      notifications and feedback suppression.
- [x] Verify real sparse-file reads beyond 4 GiB on Windows and Linux.
- [x] Record Windows and Ubuntu local transfer benchmarks in the file crate.
- [ ] Validate clipboard and native drag-and-drop on physical desktops.
      Physical input and clipboard testing requires separate authorization.
- [x] Validate the ext-only Wayland data-control path on a supporting compositor.
- [x] Add an opt-in standalone native drag-out host example.
- [x] Integrate drop targets for remote panels into a standalone native host
      with simulated devices and explicit approval. The main app remains unchanged.
- [x] Require local paste approval before retrieving copied file contents and
      verify native confirmation on isolated Windows and Xvfb displays.
- [x] Register a Windows OLE panel drop target and verify its callbacks with a
      Shell data object in a private window station. Physical gestures remain
      subject to separate authorization.

The unified project retains the earlier media worktree history. See
`PROGRESS.md`, `TASKS.md` and the crate READMEs for results and limitations.

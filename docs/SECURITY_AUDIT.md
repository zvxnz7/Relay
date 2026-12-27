# Task 010 security and reliability review

The original Task 010 review covered the Windows and Linux source at that milestone. It is a targeted
engineering review, not an independent penetration test or a release
certification.

## Trust boundaries

- Pairing binds the displayed comparison code to the TLS session and requires
  approval on both endpoints. The certificate's public key determines the
  device ID. Subsequent sessions compare the entire stored certificate.
- The QUIC server accepts unknown certificates only to run the pairing flow.
  Desktop, management and file requests require a trusted identity and the
  corresponding host-local grant. Revocation is checked during active work.
- Desktop identity files use owner-only Unix permissions or a Windows owner
  and SYSTEM DACL. Protect the user account and backups. OS keyring integration
  remains a future improvement.
- Shared libraries are explicitly configured, read-only and checked again
  after opening. Received files stay in the local inbox and are verified.
  Clipboard file contents require a separate grant and local paste approval.
- Terminals run with the agent account's permissions. A terminal grant is
  equivalent to command execution as that account. Input routing has a local
  emergency release. Linux controller input suppression is unsupported.
- Network frames have size limits and reject trailing data. Partial control
  frames survive cancellation. Unauthenticated handshakes have a timeout,
  bounded concurrency and per-address and global admission limits.

## Dependency review

Run `npm audit` and `npm run audit:rust -- --target <rust-target>` to
query current advisories. The latter queries OSV for the public versions in
Cargo.lock and uses the selected Cargo dependency graph to determine scope.
Without a target it checks the entire lockfile. Queries require network access.

On 2026-12-27 the then-reviewed Windows graph had no vulnerability findings. Bincode 1.3.3
is unmaintained and remains a migration item. The lockfile also contains
zbus 5.19.0 and associated unmaintained packages through platform-specific
upstream dependencies. [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724.html)
affects that inactive graph. The Linux graph reviewed at that time used zbus 6.9.0 instead.
Review both the resolved graph and the lockfile after dependency changes.

## Validation and limits

Windows workspace tests, Clippy, frontend checks and a private desktop launch
passed. Linux agent and instance tests, full desktop compilation and Clippy
passed using an isolated SDK on the authorized test server. Loopback QUIC
tests cover partial frames, pairing, revocation and concurrent control and bulk
traffic. The short concurrent test is not a long-duration leak test.

Physical monitor handoff, GPU encoding, 1080p and 1440p frame rates, actual
glass-to-glass latency, power transitions, live installation and startup remain
unverified. Linux desktop GUI launch requires a working WebKitGTK sandbox.
Standalone release artifacts have been deferred.

## Scoped integration review, 2026-12-27

This review covers the integrated desktop, mobile controller source and
selected trust boundaries. It is an engineering source review, not a
penetration test or a certification of a released binary.

- Desktop file sends now compare the selected peer identity with the current
  session under the session-pool lock and require an active viewer session
  with file permission. A reused session ID cannot redirect a pending drop to
  another peer. Multiple eligible sessions require a destination choice and
  confirmation. Automated tests cover mismatches and stale selections.
- The mobile Rust controller reuses the pinned identity and host authorization
  paths. Android encrypts its private identity using an Android Keystore AES
  key and disables backup. iOS stores the identity in the Keychain with
  `WhenUnlockedThisDeviceOnly` accessibility. These native storage paths
  still need device tests. The apps are foreground controllers and stop
  sessions when backgrounded, subject to the Android picker grace period.
- Settings import accepts a bounded, strict theme and locale schema and
  requires review. It does not import trust, permissions or credentials.
  Diagnostics use an explicit field allowlist and are copied only on request.
  Signed updater configuration remains disabled in development or when a
  repository and key are absent. Configured builds restrict update URLs to
  the chosen GitHub repository and require signed versions. Installation is
  blocked while sessions, terminals or the pairing host are active.
- The updater fix resolves ZIP 9.7.3. Offline locked metadata was inspected for
  Windows, Linux, Android and iOS, but it does not check vulnerabilities.
  Earlier OSV results cover the Windows and Linux graphs only. Repeat audits
  for the final lockfile and mobile targets before publishing.

A real signed update, Android and iOS builds and secure-storage behavior,
physical GPU and monitor input routing, and independent-network relay
operation remain unverified. The review does not certify third-party native
codecs, GPU drivers, external SDKs or release artifacts.

## Task 011 follow-up

The self-hosted tunnel carries the existing end-to-end TLS session. The
configured relay observes endpoint and traffic metadata. Tickets and relay
tokens must be shared privately. The application never selects a public
relay automatically.

Invitation pairing verifies the expected host fingerprint before sending a
random one-use token. The host stores a hash, checks expiry and consumes the
token under a file lock. A stolen invitation can pair one controller, so
revoke it if it may have been exposed. Repeat desktop access requires an
explicitly selected paired controller and ends when sharing stops.

The Windows OSV graph had no vulnerability findings on 2026-12-27. Bincode
1.3.3 and chrono 0.4.46 are unmaintained and remain migration items.
Independent WAN traversal, relay deployment and physical performance remain
unverified.

## Integration review, 2026-12-27

The Windows dependency graph contained ZIP extraction advisories through
`tauri-plugin-updater` 2.12.0. The updater now requires 2.14.1 and the lockfile
resolves ZIP 9.7.3. The Windows and Linux OSV graph checks report no in-scope
vulnerabilities after the update. `npm audit` reports zero vulnerabilities.
The checks still report unmaintained Bincode 1.3.3 in both graphs and Chrono
0.4.46 in the Windows graph. These remain dependency migration items.

The updater still requires signed versions. Actual signed release installation
remains unverified until a release key and repository are configured. The
audit covers resolved dependency graphs and selected trust boundaries. It is
not a penetration test.

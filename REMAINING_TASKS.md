# Relay — Remaining Development Roadmap

## Autonomous development instructions

Continue development of Relay in C:\Projects\Relay.

Before starting, read AGENTS.md, TASKS.md, PROGRESS.md, the architecture documentation and the actual implementation.

Work through the following milestones in order. Verify dependencies before beginning each milestone.

- [x] Verify completion of Tasks 001–007. Hardware validation limits are recorded in PROGRESS.md.
- [x] Complete Task 008 engineering work. Physical power and GPU checks remain.
- [x] Complete Task 009 engineering work. Installation and login tests remain.
- [x] Complete Task 010 engineering work. Physical validation and standalone
      release artifacts remain outstanding.
- [x] Complete Task 011 engineering work. Independent internet and deployment validation remain.
- [x] Complete Task 012 engineering work. Physical audio validation remains.
- [x] Complete Task 013 engineering work. Live Docker and service mutations
      require authorized host validation.
- [x] Complete Task 014 engineering work. Android native compilation passed.
      iOS builds and physical-device validation remain open.
- [x] Complete Task 015 engineering work. Physical hardware and performance
      validation remain open.
- [x] Complete Task 016 engineering work. Signed releases and installers remain
      deferred or require external credentials and target platforms.

### General development rules

- Work autonomously and continue to the next milestone upon completion.
- Do not stop after producing a plan.
- Treat the actual codebase as the source of truth.
- Reuse existing implementations instead of unnecessarily rewriting them.
- Make justified architectural decisions independently.
- Maintain the existing premium, native-feeling Relay design system.
- Support Windows and Linux desktop platforms. Do not implement macOS support.
- Support both LAN and internet connectivity.
- Prioritize security, reliability, responsiveness and low resource consumption.
- Never introduce fake functionality, fabricated metrics or misleading completion claims.
- Run relevant builds, tests, linting and regression checks after each milestone.
- Commit each completed milestone separately.
- Update this checklist, TASKS.md and PROGRESS.md after every milestone.
- Document outstanding limitations and concrete blockers.
- Do not push remotely without permission.
- Do not perform destructive system operations or install persistent privileged services on the development machine without approval.
- If a milestone requires unavailable hardware, credentials or user interaction, complete everything that can be independently verified, document the blocker and continue with other unblocked work.
- Do not mark unverified functionality as fully tested.

---

# Task 008 — Remote system management

Implement and integrate comprehensive remote workstation and server management.

Implementation is integrated and automated Windows and Linux checks cover
sampling, native terminals, permission revocation and identity-bound process
termination. NVIDIA telemetry was validated on Windows. Linux sensor
availability and real power transitions still require hardware validation.

## System monitoring

- [x] Real CPU utilization and frequency. Available temperature sensors are
      reported by the host.
- [x] RAM and swap usage.
- [x] GPU utilization, temperature, VRAM and power consumption where available.
      Live Windows NVML readings passed on an RTX 4070. The Linux Intel test
      host exposed its GPU identity without the requested sensor counters.
- [x] Disk capacity and available throughput counters.
- [x] Network throughput and interfaces.
- [x] System uptime and hardware information.
- [x] Live charts and historical metric buffers.
- [x] Configurable monitoring intervals.
- [x] Low-overhead background monitoring with a shared one-second cache.

## Process management

- [x] Remote process enumeration.
- [x] CPU and memory usage per process.
- [x] Search, sorting and filtering.
- [x] Authorized process termination.
- [x] Protection against stale process identifiers.

## Power management

- [ ] Remote shutdown. Implemented, live transition unverified.
- [ ] Restart. Implemented, live transition unverified.
- [ ] Sleep and hibernation. Implemented, live transitions unverified.
- [ ] Desktop locking. Implemented, interactive session unverified.
- [x] Wake-on-LAN with a loopback packet test.
- [ ] Scheduled power operations. Bounds, cancellation, revocation and execution
      with a fake executor passed. Real transitions require hardware validation.
- [x] Confirmation for disruptive operations.
- [x] Capability detection and permission handling.

## Remote terminal

- [x] Windows ConPTY integration.
- [x] Linux PTY integration.
- [x] Interactive PowerShell, CMD and Bash sessions.
- [x] Terminal resizing.
- [x] Multiple terminal tabs.
- [x] ANSI escape sequence support.
- [x] Session cancellation and cleanup.
- [x] Explicit authorization and permission revocation.

Integrate everything into the authenticated transport, remote agents and existing application UI.

Acceptance criterion: A user can securely monitor and manage another computer from Relay, including opening an interactive terminal and performing authorized power operations.

# Task 009 — Background agents, automatic startup and installers

Make Relay suitable for everyday use without manually launching development processes.

## Startup and background operation

- [ ] Optional automatic application launch at user login. Registration is implemented, login testing remains.
- [x] Optional launch minimized to the system tray.
- [ ] Optional remote agent startup at system boot. Service definitions exist, live boot testing remains.
- [x] Keep the pairing host running when the application window closes.
- [x] Automatic recovery of failed host tasks with bounded backoff.
- [x] Automatic reconnection after network interruptions.
- [ ] Reconnection after remote computer restart. Pairing listeners can restore, desktop sharing requires a new explicit selection.
- [x] Graceful shutdown and resource cleanup.
- [x] Persistent device preferences and permissions.

## Platform integration

- [ ] Windows startup registration. Login registration is implemented, live login testing remains.
- [x] Windows background service architecture.
- [x] Correct handling of Windows Session 0 isolation.
- [x] Linux systemd integration. Unit syntax and isolated service operation were tested.
- [ ] Linux desktop autostart. Registration is implemented, live login testing remains.
- [x] Separation of privileged services from interactive desktop processes.
- [ ] Pre-login agent availability where supported.
- [x] Secure handling of graphical login sessions.

## Installers

- [ ] Windows desktop application installer.
- [ ] Windows agent-only installation option. Installer source exists, installation remains untested.
- [ ] Linux application packages.
- [x] Linux headless agent installation option.
- [ ] Clean installation and uninstallation.
- [ ] Dependency packaging.
- [x] Version management.
- [x] Update architecture. Signed updates require a configured release channel
      and signing credentials. Production installation remains unverified.
- [x] Clear installation documentation.

## User experience

- [x] System tray menu.
- [x] Connection status indicators.
- [x] Background operation settings.
- [x] Startup configuration settings.
- [x] Agent status and troubleshooting.
- [x] Notifications for incoming sessions.

Acceptance criterion: Relay can be installed normally, configured to start automatically and remain remotely available without requiring development tools or manually started terminals.

---

# Task 010 — Security audit, reliability and first release

Prepare Relay v0.1 for practical everyday use.

## Security

- [x] Audit device identity and pairing.
- [x] Audit TLS and certificate verification.
- [x] Audit key storage.
- [x] Audit endpoint-side authorization.
- [x] Audit permission revocation.
- [x] Audit remote terminal access.
- [x] Audit filesystem access restrictions.
- [x] Audit clipboard synchronization.
- [x] Audit input capture and injection.
- [x] Audit malformed network message handling.
- [x] Audit resource exhaustion protections.
- [x] Review dependencies and known vulnerabilities.
- [x] Fix discovered security vulnerabilities.

## Reliability

- [x] Connection interruption recovery.
- [x] Agent crash recovery.
- [x] Controller crash recovery.
- [x] Emergency input release.
- [ ] Monitor disconnect handling. Physical validation remains.
- [ ] Display resolution changes. Private Linux Xvfb resize and authenticated
      reconnection passed in both directions. Physical validation remains.
- [x] Interrupted file transfer recovery.
- [ ] Long-running session stability. A 60-second private Xvfb loopback passed.
- [x] Multiple concurrent sessions.
- [ ] Memory and resource leak testing. A 60-second sample passed without stalls.
      Long-duration profiling remains.

## Performance

- [ ] Verify stable 1080p60 streaming where supported.
- [ ] Verify stable 1440p60 streaming where supported.
- [ ] Verify higher refresh rates where supported.
- [ ] Measure actual end-to-end latency.
- [ ] Measure CPU, GPU and memory consumption.
- [x] Test simultaneous streaming and file transfers. Concurrent QUIC control
      and bulk traffic passed on loopback.
- [x] Optimize identified bottlenecks. Bounded admission and partial-frame
      handling were improved. Physical streaming profiling remains.

## Release preparation

- [x] Complete onboarding.
- [x] Remove misleading placeholders.
- [x] Improve error messages. Unknown failures now point to retry and local
      diagnostics without exposing arbitrary error objects.
- [x] Verify application settings.
- [ ] Verify Windows and Linux installation.
- [x] Create user documentation.
- [x] Create troubleshooting documentation.
- [ ] Prepare versioned release artifacts.
- [x] Document remaining platform limitations.

Acceptance criterion: Relay v0.1 is a secure, installable and reliable remote desktop application with LAN and VPN connectivity.

---

# Task 011 — Automatic internet connectivity

Enable Relay to connect computers outside the same local network without requiring users to configure a VPN manually.

- [x] Direct LAN connection preference.
- [x] Direct internet connectivity through reachable addresses.
- [x] IPv4 and IPv6 addresses. Internet hosting uses an IPv4 loopback bridge.
- [x] Secure rendezvous through the configured self-hosted iroh relay.
- [ ] NAT traversal.
- [ ] UDP hole punching.
- [x] Connectivity negotiation through iroh.
- [x] Encrypted relay fallback implemented. A private HTTPS relay test verified
      token rejection, relay-only routing and host restart. Independent
      networks remain unverified.
- [ ] CGNAT compatibility through fallback mechanisms.
- [ ] Restrictive network compatibility.
- [x] Automatic connection path selection.
- [ ] Connection migration and reconnection.
- [x] Adaptive bitrate based on measured RTT and path changes.
- [x] Bandwidth and latency measurements on the tunnel.
- [x] Connection type indicators in the UI.
- [x] Self-hostable rendezvous and relay infrastructure. The upstream CLI
      rejected missing tokens with the example configuration. Docker deployment
      remains unverified.
- [x] Docker deployment documentation.
- [x] Abuse prevention and resource limits.

Preserve end-to-end encryption regardless of connection path. Rendezvous and relay infrastructure must not have access to decrypted desktop streams, clipboard contents, files or terminal sessions.

Do not require a cloud account or subscription for ordinary LAN or self-hosted operation.

Acceptance criterion: Two authorized computers on different internet connections can establish a secure remote desktop session without manual port forwarding where supported by direct connectivity or relay fallback.

---

# Task 012 — Remote audio

Implement low-latency remote audio streaming.

- [x] Windows system audio capture.
- [x] Linux system audio capture.
- [x] Audio device enumeration.
- [x] Audio output selection.
- [x] Low-latency Opus encoding and decoding.
- [x] Audio and video synchronization.
- [x] Adaptive jitter buffering.
- [x] Volume control.
- [x] Mute controls.
- [x] Configurable audio quality.
- [x] Audio device change recovery. Bounded retries are implemented.
- [x] Multiple remote session audio handling.
- [x] Optional microphone forwarding with explicit permission.
- [x] Audio bandwidth and receiver-delay measurements. Physical end-to-end
      latency, device changes and audio quality remain unverified.

Acceptance criterion: Remote desktop sessions provide synchronized, low-latency audio without significantly affecting video or input responsiveness.

---

# Task 013 — Advanced server administration

Expand Relay into a comprehensive workstation and home server management application.

## Docker

- [x] Container enumeration.
- [x] Container status and resource usage.
- [x] Start, stop and restart containers.
- [x] Container logs.
- [x] Interactive container terminals.
- [x] Docker Compose project management. Projects with multiple configuration
      files require local management.
- [x] Image and volume information.
- [x] Confirmation for destructive operations.

## Linux services

- [x] systemd service enumeration.
- [x] Service status.
- [x] Start, stop and restart services.
- [x] Service logs.
- [x] Service startup configuration.
- [x] Permission-aware management.

## Additional administration

- [x] Windows service management.
- [x] Remote scheduled task listing and execution.
- [x] Configurable command shortcuts.
- [x] Device groups.
- [x] Shared folders and libraries.
- [x] Device-specific dashboards.
- [x] Server alerts.
- [x] Resource usage history.
- [x] Headless server management.

Platform service mutations, container terminals and Compose operations require
live validation on hosts with the corresponding tools and permissions.

Use existing operating system permissions and explicit endpoint-side authorization. Do not automatically elevate privileges.

Acceptance criterion: Relay can replace several separate applications commonly used to manage personal computers and home servers.

---

# Task 014 — Mobile controllers

Implement native-feeling mobile controllers for iOS and Android.

Choose the mobile architecture based on the existing Rust networking and protocol implementation, code reuse, performance and maintainability.

- [x] Shared secure device identity.
- [x] Device discovery and pairing.
- [x] Trusted device management.
- [x] LAN connectivity.
- [x] Internet connectivity through reachable addresses and self-hosted routes.
- [ ] Hardware-accelerated remote desktop decoding. Native adapters exist;
      device decoding remains unverified.
- [x] Touch-based pointer control.
- [x] Trackpad-style gestures.
- [x] On-screen keyboard.
- [x] External keyboard and mouse support.
- [x] Remote audio.
- [x] Clipboard synchronization.
- [x] File browsing and transfers.
- [x] System monitoring.
- [x] Remote terminal.
- [x] Power management.
- [x] Portrait and landscape layouts.
- [x] Adaptive streaming for mobile networks through host path measurements.
- [x] Battery-conscious resource management with bounded queues and foreground
      sessions. Device power measurements remain pending.
- [x] Secure credential storage through Android Keystore and iOS Keychain.
- [x] Mobile application packaging sources and build instructions. Android
      native compilation passed. iOS builds and signing remain unverified.
      See [mobile validation](docs/milestones/014-mobile.md).

Mobile applications are controllers. Do not attempt unsupported mobile screen-control capabilities.

Acceptance criterion: A user can securely access and manage their Windows and Linux computers from an iPhone or Android device.

---

# Task 015 — Advanced remote desktop capabilities

Improve Relay beyond basic remote desktop functionality.

- [x] HEVC support where hardware and licensing permit. Synthetic NVENC
      round-trip passed. Physical capture remains unverified.
- [x] AV1 support where hardware and licensing permit. Synthetic NVENC
      round-trip passed. Physical capture remains unverified.
- [x] Automatic codec negotiation.
- [x] Improved adaptive bitrate and frame pacing.
- [ ] High-refresh-rate streaming. A 120 fps target exists, with sustained
      hardware performance unmeasured.
- [ ] 4K streaming optimization. Resolution-aware targets exist, with physical
      4K performance unmeasured.
- [x] Multiple simultaneous remote desktops.
- [x] Multiple remote monitors.
- [x] Persistent physical monitor assignments. Physical identity validation
      remains open.
- [x] Virtual display support where feasible through private Linux Xvfb.
- [x] Headless desktop streaming.
- [x] Improved cursor synchronization through paced pending-cursor delivery on
      Windows. Physical timing remains unverified.
- [x] Improved seamless monitor transitions. Physical handoff remains unverified.
- [x] Gamepad forwarding with separate consent. Physical devices and native
      virtual drivers remain unverified.
- [x] Remote keyboard letter-position mappings for common layouts.
- [x] Configurable streaming profiles.
- [x] Automatic quality selection.
- [x] Bandwidth prioritization between sessions.
- [x] Improved drag-and-drop between local and remote desktops with peer-bound
      destination confirmation.

Prioritize features based on actual platform capabilities and measured performance.

Acceptance criterion: Relay delivers a responsive, flexible remote desktop experience suitable for demanding everyday workflows.

---

# Task 016 — Final polish and stable release

Prepare Relay for a stable, distributable release.

- [ ] Comprehensive cross-platform testing. Windows, isolated Linux and
      Android native compilation passed. iOS and physical hardware testing remain open.
- [x] Final security review of integrated changes. External deployment and
      hardware validation remain open.
- [x] Dependency and licensing review. Review actual distribution notices and
      codec terms before releasing artifacts.
- [x] Accessibility improvements.
- [x] Keyboard navigation.
- [x] Light and dark theme consistency.
- [x] English and Polish localization for application-owned interface text.
- [x] Responsive desktop layouts.
- [x] Consistent loading and error states.
- [x] Improved onboarding and pairing experience.
- [x] Automatic update mechanism with verified update authenticity. Signed
      release setup and end-to-end installation remain unverified.
- [x] Diagnostics and troubleshooting tools.
- [x] Privacy-conscious optional diagnostic reporting.
- [x] Import and export of non-sensitive settings.
- [x] Configuration migration between versions for supported settings formats.
- [ ] Production-ready installers. Standalone installers were deferred.
- [ ] Mobile release builds. Native SDKs, signing and devices remain required.
- [x] Self-hosted infrastructure documentation.
- [x] User documentation for implemented functionality.
- [x] Developer documentation for implemented functionality.
- [x] Release notes for the development preview.
- [ ] Stable release artifacts. No signed release was produced or published.

Acceptance criterion: Relay is a polished, secure and maintainable cross-platform remote desktop and workstation management application.

---

## Completion procedure

After each milestone:

1. Verify the actual implementation.
2. Run relevant automated and live tests.
3. Fix discovered regressions.
4. Update documentation and checklist status.
5. Commit completed changes.
6. Record remaining limitations.
7. Immediately proceed to the next unblocked milestone.

Do not wait for another prompt unless a concrete blocker requires user input.

Continue until all milestones are complete or all remaining work is blocked by external requirements.

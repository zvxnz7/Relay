# PRODUCT.md — Relay product definition

## Vision

One premium, local-first desktop application that unifies:

- **AnyDesk** — remote desktop access to your own computers
- **Logitech Flow** — effortless movement of keyboard, mouse and files
  between machines
- **Moonlight** — low-latency, hardware-accelerated game-grade streaming
- **A network device dashboard** — honest visibility into every machine you
  own

The primary controller is a Windows 11 PC with two monitors. Remote devices
include Windows computers, an Ubuntu server and eventually macOS computers.
Relay is for personal use only: no cloud infrastructure, no subscriptions,
no external accounts. Everything works on the local network and nothing
leaves it unless the user explicitly sends it.

## Target user

A single technically-fluent user (the owner) who runs several personal
machines and wants fast, trustworthy access to all of them from their main
PC — without vendor clouds, telemetry or account systems.

## Feature set

| Feature            | Description                                            | Status                                      |
| ------------------ | ------------------------------------------------------ | ------------------------------------------- |
| Discovery          | Automatic detection of devices on the LAN via mDNS     | Foreground discovery and manual IP entry    |
| Pairing            | Explicit, authenticated, out-of-band-confirmed pairing | Persistent trust with code comparison       |
| Remote desktop     | Hardware-accelerated, low-latency streaming            | Foreground sessions                         |
| Remote input       | Keyboard/mouse control of remote devices               | Windows viewer, X11/Windows host            |
| Monitor assignment | Each remote desktop assigned to a physical monitor     | One session at a time                       |
| Input redirection  | Pointer/keyboard handoff between local and remote      | Windows viewer, physical validation pending |
| Global shortcuts   | Configurable switching + emergency local-input restore | Planned (M2/M6)                             |
| Power control      | Remote shutdown, restart, sleep, Wake-on-LAN           | Planned (M5)                                |
| File explorer      | Browse and manage remote filesystems                   | Planned (M4)                                |
| Transfers          | Single-file exchange to Relay Inbox                    | Foreground sessions                         |
| Shared libraries   | Persistent shared folders across devices               | Planned (M4)                                |
| Clipboard          | Shared clipboard: text and images                      | Foreground sessions                         |
| Audio              | Remote audio streamed to the controller                | Planned (M2)                                |
| Monitoring         | CPU, RAM, disk, temperature, network per device        | Planned (M5)                                |
| Terminal           | Remote shell access                                    | Planned (M5)                                |
| Linux services     | Docker and systemd management                          | Planned (M5)                                |
| Shell & navigation | Sidebar app with 9 sections, dark/light themes         | **Implemented (M0)**                        |
| Host information   | Real hostname/OS/arch/version display                  | **Implemented (M0)**                        |
| Monitor layout     | Real local monitor information                         | **Implemented (M0)**                        |

## Navigation model (implemented)

- **Overview** — status of Relay and this machine; milestone honesty panel
- **Devices** — paired computers and servers
- **Remote Desktop** — active and startable sessions
- **Displays** — physical monitor arrangement and remote assignment
- **Files** — remote explorer, transfers, shared libraries
- **Clipboard** — shared clipboard history
- **System Monitor** — metrics for local and remote machines
- **Shortcuts** — global shortcut configuration
- **Settings** — appearance, about, future preferences

## UX principles

1. **Premium, not a website in a window.** Compact sidebar, neutral dark
   surfaces, one restrained blue accent, subtle borders, consistent spacing,
   professional typography, smooth but subtle motion.
2. **Information density with calm.** Dense data, generous whitespace, no
   decoration for its own sake.
3. **Honest states.** Loading, empty and error states are always explicit.
   Unbuilt features are labelled "Planned", never faked.
4. **Dark first, light first-class.** Dark is the default; light and system
   modes are complete, not afterthoughts.
5. **Local-first trust.** No account, no cloud, no telemetry. The user sees
   exactly what Relay knows and where it is stored.
6. **Keyboard-driven power use.** Global shortcuts, fast device switching,
   and an emergency shortcut that instantly returns control to the local
   machine.

## Non-goals

- Cloud sync, remote access through NAT traversal services, accounts
- Multi-user collaboration sessions
- Mobile clients (desktop-first; Tauri mobile entry point exists but is
  not a priority)
- Gaming-grade frame pacing beyond what the streaming milestone delivers

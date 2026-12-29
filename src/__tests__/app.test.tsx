import { invoke } from "@tauri-apps/api/core";
import { render, screen, within, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { relayId } from "@/lib/device-id";
import App from "@/App";
import { NAV_SECTIONS } from "@/lib/nav";

const fixtures = vi.hoisted(() => ({
  sessions: [] as Record<string, unknown>[],
  displayError: false,
  twoDisplays: false,
  hostTrusted: [] as { deviceId: string; name: string; os: string }[],
  devices: [] as {
    deviceId: string;
    name: string;
    os: string;
    arch: string;
    agentVersion: string;
    endpoint: string;
    trusted: boolean;
    state: string;
    pairingCode?: string;
  }[],
  pending: [] as {
    requestId: string;
    controllerId: string;
    controllerName: string;
    code: string;
    expiresAtMs: number;
  }[],
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => false,
  invoke: vi.fn((command: string) => {
    if (command === "connections_list")
      return Promise.resolve({ connections: [], errors: [] });
    if (command === "updates_get")
      return Promise.resolve({
        configured: false,
        reason: "Updates are available in configured release builds.",
        automatic: true,
        phase: "idle",
        version: null,
        failure: null,
      });
    if (command === "background_get")
      return Promise.resolve({
        launchAtLogin: false,
        keepRunning: false,
        startInTray: false,
        trayAvailable: true,
        settingsError: null,
      });
    if (command === "libraries_list") return Promise.resolve([]);
    if (command === "management_grants") return Promise.resolve({});
    if (command === "wake_device") return Promise.resolve();
    if (command === "local_monitor")
      return Promise.resolve({
        metrics: {
          cpuPercent: 12,
          memoryTotal: 1024,
          memoryUsed: 512,
          swapTotal: 0,
          swapUsed: 0,
          uptimeSeconds: 3600,
          disks: [],
          networks: [],
          temperatures: [],
        },
        cpuModel: null,
        cpuFrequencyMhz: null,
        logicalCores: 4,
        physicalCores: null,
        operatingSystem: null,
        disks: [],
        gpus: [],
        batteries: [],
      });
    if (command === "management_request")
      return Promise.resolve({
        error: { message: "Host has not granted this operation" },
      });
    if (command === "connection_screens")
      return Promise.resolve([{ port: 51821, label: "Main" }]);
    if (command === "connection_quick_connect") return Promise.resolve(true);
    if (command === "sessions_list") return Promise.resolve(fixtures.sessions);
    if (command === "session_stop") return Promise.resolve();
    if (command === "devices_list") return Promise.resolve(fixtures.devices);
    if (command === "host_invitation_create")
      return Promise.resolve(["relay-invite1.test.secret", 9999999999999]);
    if (command === "host_invitation_revoke") return Promise.resolve();
    if (command === "devices_pair_invitation")
      return Promise.resolve("b".repeat(64));
    if (command === "host_status")
      return Promise.resolve({
        active: true,
        fingerprint: "a".repeat(64),
        address: "0.0.0.0:51820",
        discoveryError: null,
        controllerId: "c".repeat(64),
        pending: fixtures.pending,
        trusted: fixtures.hostTrusted,
      });
    if (
      command === "device_pair" ||
      command === "device_confirm" ||
      command === "host_pair_respond"
    )
      return Promise.resolve();
    if (command === "session_start") return Promise.resolve();
    if (command === "session_displays" && fixtures.displayError)
      return Promise.reject("Access denied");
    if (command === "session_displays")
      return Promise.resolve([
        {
          id: "screen",
          label: "Panel",
          x: -1920,
          y: 0,
          width: 1920,
          height: 1080,
        },
        ...(fixtures.twoDisplays
          ? [
              {
                id: "right",
                label: "Right panel",
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
              },
            ]
          : []),
      ]);
    if (command === "app_info") {
      return Promise.resolve({
        name: "Relay",
        version: "0.1.0-test",
        os: "windows",
        arch: "x86_64",
        hostname: "TEST-PC",
      });
    }
    return Promise.reject(new Error(`unknown command: ${command}`));
  }),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

vi.mock("@tauri-apps/api/window", () => ({
  availableMonitors: vi.fn(() => Promise.resolve([])),
}));

describe("Relay application shell", () => {
  beforeEach(() => {
    fixtures.devices.length = 0;
    fixtures.sessions.length = 0;
    fixtures.displayError = false;
    fixtures.twoDisplays = false;
    fixtures.hostTrusted.length = 0;
    fixtures.pending.length = 0;
    window.history.replaceState(null, "", "#/overview");
  });

  it("guides pairing and links to the relevant pages", async () => {
    render(<App />);
    expect(await screen.findByText("Getting connected")).toBeVisible();
    expect(screen.getByRole("link", { name: "Open Devices" })).toHaveAttribute(
      "href",
      "#/devices?add=1",
    );
    expect(
      screen.getByRole("textbox", { name: "Relay ID or IP address" }),
    ).toBeVisible();
  });

  it("lists nearby peers, excludes this host and starts pairing from the tile", async () => {
    for (const [letter, name] of [
      ["a", "Self"],
      ["b", "Nearby"],
    ] as const) {
      fixtures.devices.push({
        deviceId: letter.repeat(64),
        name,
        os: "windows",
        arch: "x86_64",
        agentVersion: "1",
        endpoint: "192.168.1.5:51820",
        trusted: false,
        state: "discovered",
      });
    }
    const user = userEvent.setup();
    render(<App />);
    await screen.findByText("Ready for requests");
    const tile = await screen.findByRole("button", { name: /Nearby.*Pair/ });
    expect(screen.queryByText("Self")).toBeNull();
    vi.mocked(invoke).mockClear();
    await user.click(tile);
    expect(invoke).toHaveBeenCalledWith("device_pair", {
      deviceId: "b".repeat(64),
    });
    expect(invoke).not.toHaveBeenCalledWith(
      "connection_quick_connect",
      expect.anything(),
    );
  });

  it.each([relayId("b".repeat(64)), "192.168.1.5"])(
    "connects a trusted tile by typing %s",
    async (target) => {
      fixtures.devices.push({
        deviceId: "b".repeat(64),
        name: "Trusted PC",
        os: "linux",
        arch: "x86_64",
        agentVersion: "1",
        endpoint: "192.168.1.5:51820",
        trusted: true,
        state: "connected",
      });
      const user = userEvent.setup();
      render(<App />);
      await screen.findByText("Trusted PC");
      await user.type(
        screen.getByRole("textbox", { name: "Relay ID or IP address" }),
        target + "{Enter}",
      );
      await waitFor(() =>
        expect(invoke).toHaveBeenCalledWith(
          "connection_quick_connect",
          expect.objectContaining({
            peer: "b".repeat(64),
            address: "192.168.1.5:51820",
          }),
        ),
      );
    },
  );
  it("keeps typed connections from confirming a pending comparison", async () => {
    fixtures.devices.push({
      deviceId: "d".repeat(64),
      name: "Pending",
      os: "windows",
      arch: "x86_64",
      agentVersion: "1",
      endpoint: "192.168.1.7:51820",
      trusted: false,
      state: "pairing",
      pairingCode: "550012",
    });
    const user = userEvent.setup();
    render(<App />);
    await screen.findByText("Pending");
    await user.type(
      screen.getByRole("textbox", { name: "Relay ID or IP address" }),
      "192.168.1.7{Enter}",
    );
    expect(
      await screen.findByText("Compare codes on the computer tile first."),
    ).toBeVisible();
    expect(invoke).not.toHaveBeenCalledWith(
      "device_confirm",
      expect.anything(),
    );
  });
  it("allows explicit approval from Overview without opening Devices", async () => {
    fixtures.pending.push({
      requestId: "nearby",
      controllerId: "c".repeat(64),
      controllerName: "Notebook",
      code: "473852",
      expiresAtMs: 9999999999999,
    });
    const user = userEvent.setup();
    render(<App />);
    await screen.findByText("473852");
    expect(screen.getByRole("heading", { name: "Overview" })).toBeVisible();
    await user.click(
      screen.getByRole("button", { name: /Pair and allow access/ }),
    );
    expect(invoke).toHaveBeenCalledWith("host_pair_respond", {
      requestId: "nearby",
      approve: true,
      allowAccess: true,
    });
  });

  it("connects from Overview and refreshes the session immediately", async () => {
    fixtures.devices.push({
      deviceId: "b".repeat(64),
      name: "Trusted PC",
      os: "linux",
      arch: "x86_64",
      agentVersion: "1",
      endpoint: "127.0.0.1:51820",
      trusted: true,
      state: "connected",
    });
    window.history.replaceState(null, "", "#/overview");
    const user = userEvent.setup();
    render(<App />);
    const button = await screen.findByRole("button", {
      name: /Trusted PC.*Connect/,
    });
    expect(screen.queryByText("Getting connected")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Window" }));
    expect(screen.getByRole("button", { name: "Window" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    vi.mocked(invoke).mockClear();
    await user.click(button);
    localStorage.removeItem("relay.viewer.windowed");
    expect(invoke).toHaveBeenCalledWith("connection_quick_connect", {
      peer: "b".repeat(64),
      address: "127.0.0.1:51820",
      port: null,
      replace: null,
      windowed: true,
    });
    expect(invoke).toHaveBeenCalledWith("sessions_list");
    await screen.findByRole("button", { name: "Connect to verified host" });
    expect(
      vi.mocked(invoke).mock.calls.filter(([name]) => name === "devices_list"),
    ).toHaveLength(1);
  });
  it("shows real monitor responses and requires host permission for remote metrics", async () => {
    fixtures.devices.push({
      deviceId: "b".repeat(64),
      name: "Trusted PC",
      os: "linux",
      arch: "x86_64",
      agentVersion: "1",
      endpoint: "127.0.0.1:51820",
      trusted: true,
      state: "connected",
    });
    window.history.replaceState(null, "", "#/system-monitor");
    const user = userEvent.setup();
    render(<App />);
    expect(await screen.findByText("CPU · 12.0%")).toBeVisible();
    await user.selectOptions(
      screen.getByLabelText("Monitor device"),
      "b".repeat(64),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Host has not granted this operation",
    );
    expect(invoke).toHaveBeenCalledWith("management_request", {
      peer: "b".repeat(64),
      endpoint: "127.0.0.1:51820",
      request: "monitor",
    });
  });

  it("saves a local wake profile and confirms remote sleep", async () => {
    fixtures.devices.push({
      deviceId: "c".repeat(64),
      name: "Linux host",
      os: "linux",
      arch: "x86_64",
      agentVersion: "1",
      endpoint: "127.0.0.1:51820",
      trusted: true,
      state: "connected",
    });
    window.history.replaceState(null, "", "#/devices");
    const user = userEvent.setup();
    render(<App />);
    await user.click(
      await screen.findByRole("button", { name: "Device options" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Wake settings" }),
    );
    await user.type(
      screen.getByLabelText("Device MAC address"),
      "02:11:22:33:44:55",
    );
    await user.type(
      screen.getByLabelText("Device wake destination"),
      "192.168.1.255:9",
    );
    await user.click(
      screen.getByRole("button", { name: "Save wake settings" }),
    );
    await user.click(screen.getByRole("button", { name: "Wake host" }));
    expect(invoke).toHaveBeenCalledWith("wake_device", {
      mac: "02:11:22:33:44:55",
      endpoint: "192.168.1.255:9",
    });
    await user.click(screen.getByRole("button", { name: "Sleep host" }));
    await user.click(screen.getByRole("button", { name: "Confirm sleep" }));
    expect(invoke).toHaveBeenCalledWith("management_request", {
      peer: "c".repeat(64),
      endpoint: "127.0.0.1:51820",
      request: { power: { action: "sleep" } },
    });
    localStorage.removeItem("relay.wake." + "c".repeat(64));
  });

  it("shows independent sessions and disconnects the selected view", async () => {
    fixtures.sessions.push(
      {
        id: "view:left",
        phase: "connected",
        host: false,
        display: "Left",
        videoFps: 59,
        decodeMs: 8.44,
        presentMs: 0.23,
        frames: 235,
        detail: "Viewing",
        peer: "a",
      },
      {
        id: "view:right",
        phase: "connected",
        host: false,
        display: "Right",
        detail: "Viewing",
        peer: "b",
      },
    );
    window.history.replaceState(null, "", "#/remote-desktop");
    const user = userEvent.setup();
    render(<App />);
    expect(await screen.findByText("Viewing · Left")).toBeVisible();
    expect(screen.getByText("Viewing · Right")).toBeVisible();
    expect(screen.getByText("59 FPS")).toBeVisible();
    expect(screen.getByText("Decode · 8.4 ms")).not.toBeVisible();
    await user.click(
      screen.getAllByRole("button", { name: "Session details" })[0]!,
    );
    expect(screen.getByText("Decode · 8.4 ms")).toBeVisible();
    expect(screen.getByText("Render submission · 0.2 ms")).toBeVisible();
    expect(screen.getAllByText(/^[0-9]+ FPS$/)).toHaveLength(1);
    await user.click(
      screen.getAllByRole("button", { name: "Select session" })[1]!,
    );
    await user.click(screen.getAllByRole("button", { name: "Disconnect" })[1]!);
    expect(invoke).toHaveBeenCalledWith("session_stop", { id: "view:right" });
  });

  it("shares another host display on a distinct port with the same controller", async () => {
    const peer = "b".repeat(64);
    fixtures.twoDisplays = true;
    fixtures.hostTrusted.push({
      deviceId: peer,
      name: "Controller",
      os: "windows",
    });
    fixtures.sessions.push({
      id: "host:screen",
      phase: "connected",
      host: true,
      display: "Panel",
      detail: "Sharing",
      peer,
      listenPort: 51821,
    });
    window.history.replaceState(null, "", "#/remote-desktop");
    const user = userEvent.setup();
    render(<App />);
    expect(await screen.findByText("Listen port · 51821")).toBeVisible();
    await user.click(
      screen.getByRole("button", { name: "Start a desktop session" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Display 2 Right panel" }),
    );
    await user.click(
      screen.getByRole("button", { name: "Allow this peer to view my screen" }),
    );
    expect(invoke).toHaveBeenCalledWith("session_start", {
      rememberAccess: false,
      request: expect.objectContaining({
        host: true,
        peer,
        display: "right",
        address: "0.0.0.0:51822",
      }),
    });
  });

  it("opens each sidebar destination and highlights the current link", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: "Tools" }));
    for (const { label, path } of NAV_SECTIONS.flatMap(
      (section) => section.items,
    )) {
      const link = screen.getByRole("link", { name: label });
      await user.click(link);
      expect(
        await screen.findByRole("heading", { name: label, level: 1 }),
      ).toBeVisible();
      expect(link).toHaveAttribute("aria-current", "page");
      expect(window.location.hash).toBe("#" + path);
    }
  });

  it("recovers from an unknown URL", async () => {
    window.history.replaceState(null, "", "#/missing");
    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole("link", { name: "Back to Overview" }));
    await userEvent.click(await screen.findByText("This machine"));
    expect(await screen.findByText("TEST-PC")).toBeVisible();
  });

  it("shows a serialized command failure", async () => {
    vi.mocked(invoke).mockRejectedValueOnce({
      kind: "hostname",
      message: "Hostname unavailable",
    });
    render(<App />);
    expect(await screen.findByText("Hostname unavailable")).toBeVisible();
  });

  it("shows monitor errors separately from an empty list", async () => {
    window.history.replaceState(null, "", "#/displays");
    fixtures.displayError = true;
    render(<App />);
    expect(await screen.findByText("Access denied")).toBeVisible();
    expect(screen.queryByText("No monitors detected")).toBeNull();
  });

  it("assigns the selected physical display through the desktop form", async () => {
    window.history.replaceState(null, "", "#/displays");
    const user = userEvent.setup();
    render(<App />);
    expect(
      await screen.findByRole("button", { name: "Display 1 Panel" }),
    ).toHaveAttribute("aria-pressed", "true");
    const assign = screen.getByRole("link", { name: "Assign remote desktop" });
    expect(assign).toHaveAttribute("href", "#/remote-desktop?display=screen");
    await user.click(assign);
    expect(
      await screen.findByRole("button", { name: "Display 1 Panel" }),
    ).toHaveAttribute("aria-pressed", "true");
  });

  it("only checks native modules on request and supports retry", async () => {
    window.history.replaceState(null, "", "#/settings");
    const user = userEvent.setup();
    vi.mocked(invoke).mockClear();
    render(<App />);
    await screen.findByRole("switch", { name: "Launch at login" });
    await user.click(screen.getByRole("tab", { name: "Diagnostics" }));
    await screen.findByText("TEST-PC");
    expect(invoke).not.toHaveBeenCalledWith("native_report");
    const button = screen.getByRole("button", { name: "Check this computer" });
    vi.mocked(invoke).mockRejectedValueOnce({ message: "Layout unavailable" });
    await user.click(button);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Layout unavailable",
    );
    vi.mocked(invoke).mockResolvedValueOnce({
      displays: 2,
      fileChunkBytes: 4194304,
      clipboardBytes: 16777216,
    });
    await user.click(button);
    expect(invoke).toHaveBeenLastCalledWith("native_report");
    expect(await screen.findByText("4 MiB")).toBeVisible();
    expect(screen.getByText("16 MiB")).toBeVisible();
  });

  it("defaults Windows viewers to control and remembers view only per trusted computer", async () => {
    fixtures.devices.push({
      deviceId: "b".repeat(64),
      name: "Trusted PC",
      os: "windows",
      arch: "x86_64",
      agentVersion: "1",
      endpoint: "127.0.0.1:51820",
      trusted: true,
      state: "connected",
    });
    window.history.replaceState(null, "", "#/remote-desktop");
    const user = userEvent.setup();
    render(<App />);
    const start = await screen.findByRole("button", {
      name: "Connect to verified host",
    });
    expect(start).toBeDisabled();
    await screen.findByRole("button", { name: "Display 1 Panel" });
    await user.selectOptions(
      await screen.findByLabelText("Paired computer"),
      "b".repeat(64),
    );
    expect(start).toBeEnabled();
    expect(
      screen.getByRole("button", { name: "Advanced network settings" }),
    ).toHaveAttribute("aria-expanded", "false");
    expect(screen.getByLabelText("Host IP address and port")).toHaveValue(
      "127.0.0.1:51821",
    );
    const control = screen.getByRole("switch", { name: "Keyboard and mouse" });
    expect(control).toBeChecked();
    await user.click(control);
    expect(localStorage.getItem("relay.viewer.control." + "b".repeat(64))).toBe(
      "false",
    );
    await user.selectOptions(screen.getByLabelText("Paired computer"), "");
    await user.selectOptions(
      screen.getByLabelText("Paired computer"),
      "b".repeat(64),
    );
    expect(control).not.toBeChecked();
    localStorage.removeItem("relay.viewer.control." + "b".repeat(64));
    await user.click(screen.getByRole("button", { name: "Permissions" }));
    const gamepad = screen.getByRole("switch", { name: "Gamepad forwarding" });
    await user.click(gamepad);
    expect(gamepad).toHaveAttribute("data-state", "checked");
    await user.click(gamepad);
    await user.click(start);
    expect(invoke).toHaveBeenCalledWith("session_start", {
      rememberAccess: true,
      request: {
        address: "127.0.0.1:51821",
        display: "screen",
        host: false,
        keepAvailable: false,
        keyboardMapping: "physical",
        internet: null,
        peer: "b".repeat(64),
        control: false,
        gamepad: false,
        clipboard: false,
        files: false,
        clipboardFiles: false,
        audio: false,
        microphone: false,
        audioOptions: {
          quality: "standard",
          volume: 100,
          muted: false,
          device: null,
          microphoneDevice: null,
        },
      },
    });
  });
  it("clears permissions and private route fields when the selected peer changes", async () => {
    for (const [id, name, endpoint] of [
      ["b", "Computer B", "127.0.0.1:51820"],
      ["c", "Computer C", "127.0.0.2:51820"],
    ] as const) {
      fixtures.devices.push({
        deviceId: id.repeat(64),
        name,
        endpoint,
        os: "windows",
        arch: "x86_64",
        agentVersion: "1",
        trusted: true,
        state: "connected",
      });
    }
    window.history.replaceState(null, "", "#/remote-desktop");
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole("option", { name: "Computer B" });
    await user.click(
      await screen.findByRole("button", { name: "Display 1 Panel" }),
    );
    const peer = screen.getByLabelText("Paired computer");
    await user.selectOptions(peer, "b".repeat(64));
    await user.click(screen.getByRole("button", { name: "Permissions" }));
    const gamepad = screen.getByRole("switch", { name: "Gamepad forwarding" });
    const microphone = screen.getByRole("switch", {
      name: "Controller microphone",
    });
    const clipboard = screen.getByRole("switch", { name: "Shared clipboard" });
    expect(gamepad).toHaveAccessibleDescription(/first compatible controller/);
    await user.click(gamepad);
    await user.click(microphone);
    await user.click(clipboard);
    await user.click(
      screen.getByRole("button", { name: "Advanced network settings" }),
    );
    const address = screen.getByLabelText("Host IP address and port");
    await user.clear(address);
    await user.type(address, "10.0.0.1:1234");
    const internet = screen.getByRole("switch", {
      name: "Use self-hosted internet connectivity",
    });
    await user.click(internet);
    await user.type(
      screen.getByLabelText("Host connection ticket"),
      "relay1.private",
    );
    await user.type(
      screen.getByLabelText("Relay access token (if required)"),
      "private-token",
    );
    await user.selectOptions(peer, "c".repeat(64));
    expect(gamepad).not.toBeChecked();
    expect(microphone).not.toBeChecked();
    expect(clipboard).not.toBeChecked();
    expect(screen.getByLabelText("Host connection ticket")).toHaveValue("");
    expect(
      screen.getByLabelText("Relay access token (if required)"),
    ).toHaveValue("");
    expect(address).toHaveValue("127.0.0.2:51821");
    await user.click(internet);
    await user.click(
      screen.getByRole("button", { name: "Connect to verified host" }),
    );
    expect(invoke).toHaveBeenCalledWith(
      "session_start",
      expect.objectContaining({
        request: expect.objectContaining({
          peer: "c".repeat(64),
          gamepad: false,
          microphone: false,
          clipboard: false,
        }),
      }),
    );
    await user.selectOptions(peer, "b".repeat(64));
    expect(gamepad).not.toBeChecked();
  });

  it("requires a fresh host decision for remembered or repeat access after changing peers", async () => {
    fixtures.hostTrusted.push(
      { deviceId: "b".repeat(64), name: "Controller B", os: "windows" },
      { deviceId: "c".repeat(64), name: "Controller C", os: "windows" },
    );
    window.history.replaceState(null, "", "#/remote-desktop");
    const user = userEvent.setup();
    render(<App />);
    await user.click(
      await screen.findByRole("button", { name: "Share this PC" }),
    );
    await screen.findByRole("option", { name: "Controller B" });
    const peer = screen.getByLabelText("Paired computer");
    await user.selectOptions(peer, "b".repeat(64));
    await user.click(screen.getByRole("button", { name: "Permissions" }));
    await user.click(
      screen.getByRole("switch", { name: "Gamepad forwarding" }),
    );
    await user.click(
      screen.getByRole("switch", { name: "Remember access on this computer" }),
    );
    await user.selectOptions(peer, "c".repeat(64));
    expect(
      screen.getByRole("switch", { name: "Gamepad forwarding" }),
    ).not.toBeChecked();
    expect(
      screen.getByRole("switch", { name: "Remember access on this computer" }),
    ).not.toBeChecked();
    const repeat = screen.getByRole("switch", {
      name: "Allow repeat connections",
    });
    await user.click(repeat);
    await user.selectOptions(peer, "b".repeat(64));
    expect(
      screen.getByRole("switch", { name: "Allow repeat connections" }),
    ).not.toBeChecked();
  });

  it("announces gamepad consent in Polish", async () => {
    window.localStorage.setItem("relay.locale.v1", "pl");
    try {
      window.history.replaceState(null, "", "#/remote-desktop");
      render(<App />);
      await userEvent.click(
        await screen.findByRole("button", { name: "Uprawnienia" }),
      );
      const gamepad = await screen.findByRole("switch", {
        name: "Przekazywanie gamepada",
      });
      expect(gamepad).toHaveAccessibleDescription(
        /bez blokowania lokalnych aplikacji/,
      );
      expect(
        screen.getByText(/Pozostałe uprawnienia są resetowane/),
      ).toBeVisible();
    } finally {
      window.localStorage.removeItem("relay.locale.v1");
    }
  });

  it("renders every navigation entry", async () => {
    render(<App />);
    await userEvent.click(await screen.findByRole("button", { name: "Tools" }));
    const labels = NAV_SECTIONS.flatMap((section) =>
      section.items.map((item) => item.label),
    );
    expect(labels).toHaveLength(10);
    for (const label of labels) {
      expect(screen.getByRole("link", { name: label })).toBeInTheDocument();
    }
  });

  it("opens on Overview and shows real host information", async () => {
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: "Overview" }),
    ).toBeInTheDocument();
    expect(await screen.findByText("TEST-PC")).toBeInTheDocument();
  });

  it("navigates to Devices and shows the paired-devices empty state", async () => {
    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("link", { name: "Devices" }));

    expect(
      await screen.findByRole("heading", { name: "Devices" }),
    ).toBeInTheDocument();
    expect(await screen.findByText("No computers found")).toBeInTheDocument();
  });

  it("shows pairing codes and requires explicit approval on each side", async () => {
    fixtures.devices.push({
      deviceId: "b".repeat(64),
      name: "Remote",
      os: "linux",
      arch: "x86_64",
      agentVersion: "1",
      endpoint: "127.0.0.1:51820",
      trusted: false,
      state: "pairing",
      pairingCode: "123456",
    });
    fixtures.pending.push({
      requestId: "request",
      controllerId: "c".repeat(64),
      controllerName: "Controller",
      code: "654321",
      expiresAtMs: 9999999999999,
    });
    window.history.replaceState(null, "", "#/devices");
    const user = userEvent.setup();
    render(<App />);
    expect(await screen.findByText("123456")).toBeVisible();
    expect(await screen.findByText("654321")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Codes match" }));
    expect(invoke).toHaveBeenCalledWith("device_confirm", {
      deviceId: "b".repeat(64),
    });
    await user.click(
      screen.getByRole("button", { name: "Codes match · Pair only" }),
    );
    expect(invoke).toHaveBeenCalledWith("host_pair_respond", {
      requestId: "request",
      approve: true,
    });
    await user.click(
      screen.getByRole("button", { name: /Pair and allow access/ }),
    );
    expect(invoke).toHaveBeenCalledWith("host_pair_respond", {
      requestId: "request",
      approve: true,
      allowAccess: true,
    });
  });

  it("connects once after the selected peer is trusted and shares a screen", async () => {
    const peer = "b".repeat(64);
    fixtures.devices.push({
      deviceId: peer,
      name: "Test Host",
      os: "windows",
      arch: "x86_64",
      agentVersion: "1",
      endpoint: "127.0.0.1:51820",
      trusted: false,
      state: "pairing",
      pairingCode: "123456",
    });
    window.history.replaceState(null, "", "#/devices");
    const user = userEvent.setup();
    render(<App />);
    vi.mocked(invoke).mockClear();
    await user.click(
      await screen.findByRole("button", { name: /Codes match · Connect/ }),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "connection_quick_connect",
      expect.anything(),
    );
    Object.assign(fixtures.devices[0]!, {
      trusted: true,
      state: "connected",
      pairingCode: null,
    });
    await waitFor(
      () =>
        expect(invoke).toHaveBeenCalledWith(
          "connection_quick_connect",
          expect.objectContaining({ peer, address: "127.0.0.1:51820" }),
        ),
      { timeout: 3000 },
    );
  });

  it("creates and revokes an invitation and pairs from a pasted invitation", async () => {
    window.history.replaceState(null, "", "#/devices");
    const user = userEvent.setup();
    render(<App />);
    await user.click(
      await screen.findByRole("button", { name: "Pairing invitation" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Create invitation" }),
    );
    expect(
      await screen.findByLabelText("Generated pairing invitation"),
    ).toHaveValue("relay-invite1.test.secret");
    await user.click(screen.getByRole("button", { name: "Revoke invitation" }));
    expect(
      screen.queryByLabelText("Generated pairing invitation"),
    ).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Add a computer" }));
    await user.click(screen.getByRole("button", { name: "Invitation" }));
    await user.type(
      screen.getByLabelText("Pairing invitation", { selector: "input" }),
      "relay-invite1.test.secret",
    );
    await user.click(screen.getByRole("button", { name: "Pair computer" }));
    expect(invoke).toHaveBeenCalledWith("devices_pair_invitation", {
      invitation: "relay-invite1.test.secret",
      address: null,
    });
  });

  it("pairs a known device ID with an optional reachable address", async () => {
    window.history.replaceState(null, "", "#/devices?add=1");
    const user = userEvent.setup();
    render(<App />);
    const form = screen.getByRole("form", { name: "Pair using a device ID" });
    const submit = within(form).getByRole("button", {
      name: "Pair by device ID",
    });
    expect(submit).toBeDisabled();
    const id = "a".repeat(64);
    await user.type(within(form).getByLabelText("Host device ID"), id);
    await user.type(
      within(form).getByLabelText("Optional host IP and port"),
      "192.168.1.20:51820",
    );
    await user.click(submit);
    expect(invoke).toHaveBeenCalledWith("devices_pair_id", {
      deviceId: id,
      address: "192.168.1.20:51820",
    });
  });
});

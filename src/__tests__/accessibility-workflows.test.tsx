import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { ThemeProvider } from "next-themes";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LocaleProvider } from "@/components/locale-provider";
import { AppShell } from "@/components/layout/app-shell";
import { DevicesPage } from "@/pages/devices";
import { BackgroundPanel } from "@/components/background-panel";
import { UpdatePanel } from "@/components/update-panel";
import { SettingsTransfer } from "@/components/settings-transfer";
import { LOCALE_KEY } from "@/lib/localization";

const fixtures = vi.hoisted(() => ({
  forget: vi.fn(),
  revoke: vi.fn(),
  run: vi.fn(),
}));

vi.mock("@/hooks/use-session", async () => {
  const { createContext } = await import("react");
  const session = {
    refresh: vi.fn(),
    active: false,
    busy: false,
    error: "",
    run: vi.fn(),
  };
  return {
    SessionContext: createContext(null),
    useSessionManager: () => session,
    useSession: () => session,
  };
});
vi.mock("@/hooks/use-admin-workspace", () => ({ AdminSampler: () => null }));
vi.mock("@/hooks/use-devices", () => ({
  useDevices: () => ({
    status: "ready",
    data: [
      {
        deviceId: "a".repeat(64),
        name: "Workstation",
        os: "windows",
        endpoint: "127.0.0.1:51820",
        trusted: true,
        state: "connected",
      },
    ],
    actions: { forget: fixtures.forget },
    refresh: vi.fn(),
  }),
}));
vi.mock("@/hooks/use-host", () => ({
  useHost: () => ({
    status: "ready",
    data: {
      active: false,
      fingerprint: "b".repeat(64),
      pending: [],
      trusted: [{ deviceId: "c".repeat(64), name: "Controller", os: "linux" }],
    },
    run: fixtures.run,
  }),
}));
vi.mock("@/components/saved-connections", () => ({
  SavedConnections: () => null,
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

beforeEach(() => {
  localStorage.setItem(LOCALE_KEY, "pl");
  vi.mocked(invoke).mockReset();
  vi.mocked(invoke).mockImplementation((command) => {
    if (command === "background_get")
      return Promise.resolve({
        launchAtLogin: false,
        keepRunning: false,
        startInTray: false,
        trayAvailable: true,
        settingsError: null,
      });
    if (command === "updates_get")
      return Promise.resolve({
        configured: true,
        automatic: true,
        phase: "current",
        reason: null,
        version: null,
        failure: null,
      });
    return Promise.resolve("completed");
  });
  fixtures.forget.mockReset();
  fixtures.run.mockReset();
});

afterEach(() => {
  localStorage.removeItem(LOCALE_KEY);
});

function localized(children: React.ReactNode) {
  return (
    <LocaleProvider>
      <ThemeProvider attribute="class" defaultTheme="dark">
        <MemoryRouter>{children}</MemoryRouter>
      </ThemeProvider>
    </LocaleProvider>
  );
}

describe("accessible shell and device workflows", () => {
  it("skips navigation without changing routes and focuses the new page on navigation", async () => {
    const user = userEvent.setup();
    render(
      localized(
        <Routes>
          <Route element={<AppShell />}>
            <Route path="/" element={<p>Overview content</p>} />
            <Route path="/devices" element={<p>Devices content</p>} />
          </Route>
        </Routes>,
      ),
    );
    await user.tab();
    expect(
      screen.getByRole("link", { name: "Przejdź do treści głównej" }),
    ).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(screen.getByRole("main")).toHaveFocus();
    expect(screen.getByText("Overview content")).toBeVisible();
    const devices = screen.getByRole("link", { name: "Urządzenia" });
    await user.click(devices);
    expect(screen.getByRole("main", { name: "Urządzenia" })).toHaveFocus();
    expect(devices).toHaveAttribute("aria-current", "page");
  });

  it("labels pairing fields in Polish and restores focus after cancelling a destructive dialog", async () => {
    const user = userEvent.setup();
    render(localized(<DevicesPage />));
    expect(
      screen.queryByLabelText("Zaproszenie do parowania", {
        selector: "input",
      }),
    ).toBeNull();
    await user.click(screen.getByRole("button", { name: "Dodaj komputer" }));
    await user.click(screen.getByRole("button", { name: "Zaproszenie" }));
    expect(
      screen.getByLabelText("Zaproszenie do parowania", { selector: "input" }),
    ).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Adres IP" }));

    expect(screen.getByLabelText("Adres IP i port urządzenia")).toBeVisible();
    const workstation = screen.getByRole("group", { name: "Workstation" });
    await user.click(
      within(workstation).getByRole("button", { name: "Opcje urządzenia" }),
    );

    const sleep = within(workstation).getByRole("button", {
      name: "Uśpij hosta",
    });
    await user.click(sleep);
    const dialog = screen.getByRole("alertdialog", {
      name: "Uśpić tego hosta?",
    });
    const cancel = within(dialog).getByRole("button", { name: "Anuluj" });
    await waitFor(() => expect(cancel).toHaveFocus());
    await user.tab();
    expect(
      within(dialog).getByRole("button", { name: "Potwierdź uśpienie" }),
    ).toHaveFocus();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(sleep).toHaveFocus());
    expect(invoke).not.toHaveBeenCalledWith(
      "management_request",
      expect.anything(),
    );
    await user.click(sleep);
    await user.click(
      within(screen.getByRole("alertdialog")).getByRole("button", {
        name: "Potwierdź uśpienie",
      }),
    );
    expect(invoke).toHaveBeenCalledWith("management_request", {
      peer: "a".repeat(64),
      endpoint: "127.0.0.1:51820",
      request: { power: { action: "sleep" } },
    });
  });

  it("keeps a failed connection beside the computer and retries the same endpoint", async () => {
    const user = userEvent.setup();
    render(localized(<DevicesPage />));
    vi.mocked(invoke).mockRejectedValueOnce(new Error("Host offline"));
    await user.click(screen.getByRole("button", { name: "Połącz" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Host offline");
    await user.click(screen.getByRole("button", { name: "Ponów" }));
    expect(invoke).toHaveBeenLastCalledWith("connection_quick_connect", {
      peer: "a".repeat(64),
      address: "127.0.0.1:51820",
      port: null,
      replace: null,
      windowed: false,
    });
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("returns focus to wake settings after saving", async () => {
    const user = userEvent.setup();
    render(localized(<DevicesPage />));
    await user.click(screen.getByRole("button", { name: "Opcje urządzenia" }));
    const trigger = screen.getByRole("button", {
      name: "Ustawienia wybudzania",
    });
    await user.click(trigger);
    expect(trigger).toHaveAttribute("aria-expanded", "true");
    fireEvent.change(screen.getByLabelText("Adres MAC urządzenia"), {
      target: { value: "02:11:22:33:44:55" },
    });
    fireEvent.change(screen.getByLabelText("Adres docelowy wybudzania"), {
      target: { value: "192.168.1.255:9" },
    });
    await user.click(
      screen.getByRole("button", { name: "Zapisz ustawienia wybudzania" }),
    );
    expect(trigger).toHaveFocus();
    expect(trigger).toHaveAttribute("aria-expanded", "false");
    localStorage.removeItem("relay.wake." + "a".repeat(64));
  });

  it("requires confirmation before forgetting a trusted computer", async () => {
    const user = userEvent.setup();
    render(localized(<DevicesPage />));
    const workstation = screen.getByRole("group", { name: "Workstation" });
    await user.click(
      within(workstation).getByRole("button", { name: "Opcje urządzenia" }),
    );

    await user.click(
      within(workstation).getByRole("button", { name: "Zapomnij" }),
    );
    expect(fixtures.forget).not.toHaveBeenCalled();
    const dialog = screen.getByRole("alertdialog", {
      name: "Zapomnieć ten komputer?",
    });
    await user.click(
      within(dialog).getByRole("button", { name: "Potwierdź zapomnienie" }),
    );
    expect(fixtures.forget).toHaveBeenCalledWith("a".repeat(64));
  });
});

describe("accessible settings workflows", () => {
  it("associates translated switch labels and descriptions", async () => {
    render(
      localized(
        <>
          <BackgroundPanel />
          <UpdatePanel />
        </>,
      ),
    );
    const login = await screen.findByRole("switch", {
      name: "Uruchamiaj przy logowaniu",
    });
    expect(login).toHaveAccessibleDescription(
      "Zarejestruj Relay dla sesji pulpitu tego użytkownika.",
    );
    expect(
      await screen.findByRole("switch", { name: "Automatyczne aktualizacje" }),
    ).toHaveAccessibleDescription(
      "Sprawdzaj okresowo i weryfikuj nowe wydania w tle.",
    );
  });

  it("moves focus to the import preview and returns it on cancellation", async () => {
    const user = userEvent.setup();
    render(localized(<SettingsTransfer />));
    const input = screen.getByRole("textbox", {
      name: "Wklej ustawienia JSON",
    });
    fireEvent.change(input, {
      target: { value: '{"version":1,"theme":"light","locale":"en"}' },
    });
    const review = screen.getByRole("button", { name: "Sprawdź import" });
    await user.click(review);
    const preview = screen.getByRole("region", { name: "Podgląd importu" });
    await waitFor(() => expect(preview).toHaveFocus());
    await user.click(within(preview).getByRole("button", { name: "Anuluj" }));
    expect(review).toHaveFocus();
    expect(
      screen.queryByRole("region", { name: "Podgląd importu" }),
    ).toBeNull();
  });
});

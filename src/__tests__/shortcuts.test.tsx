import { invoke } from "@tauri-apps/api/core";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { ShortcutsPage } from "@/pages/shortcuts";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  vi.resetAllMocks();
});

it("loads and saves distinct shortcut bindings", async () => {
  Reflect.set(window, "__TAURI_INTERNALS__", {});
  const bindings = { next: "Control+Alt+F9", previous: "Control+Alt+F10" };
  vi.mocked(invoke).mockResolvedValue({
    bindings,
    supported: true,
    registered: true,
    error: null,
  });
  const user = userEvent.setup();
  render(<ShortcutsPage />);
  expect(await screen.findByText("Shortcuts are registered.")).toBeVisible();
  await user.selectOptions(
    screen.getByLabelText("Next assigned monitor"),
    "Control+Alt+F8",
  );
  await user.click(screen.getByRole("button", { name: "Save shortcuts" }));
  expect(invoke).toHaveBeenCalledWith("shortcuts_set", {
    bindings: { ...bindings, next: "Control+Alt+F8" },
  });
});

it("prevents duplicate shortcuts and displays registration failures", async () => {
  Reflect.set(window, "__TAURI_INTERNALS__", {});
  vi.mocked(invoke).mockResolvedValue({
    bindings: { next: "Control+Alt+F9", previous: "Control+Alt+F10" },
    supported: true,
    registered: false,
    error: "Shortcut already registered",
  });
  const user = userEvent.setup();
  render(<ShortcutsPage />);
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "Shortcut already registered",
  );
  await user.selectOptions(
    screen.getByLabelText("Previous assigned monitor"),
    "Control+Alt+F9",
  );
  expect(screen.getByRole("button", { name: "Save shortcuts" })).toBeDisabled();
});

it("disables switching shortcuts on unsupported controllers", async () => {
  Reflect.set(window, "__TAURI_INTERNALS__", {});
  vi.mocked(invoke).mockResolvedValue({
    bindings: { next: "Control+Alt+F9", previous: "Control+Alt+F10" },
    supported: false,
    registered: false,
    error: null,
  });
  render(<ShortcutsPage />);
  expect(
    await screen.findByText(/requires a Windows controller/),
  ).toBeVisible();
  expect(screen.getByRole("button", { name: "Save shortcuts" })).toBeDisabled();
});

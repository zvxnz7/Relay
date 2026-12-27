import "@testing-library/jest-dom/vitest";

// jsdom does not implement layout observation used by Radix Switch.
if (!globalThis.ResizeObserver) {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

import "@testing-library/jest-dom/vitest";
import { configure } from "@testing-library/react";

// Lazy pages can take longer to load while the Rust workspace is compiling.
configure({ asyncUtilTimeout: 5000 });

// jsdom does not implement layout observation used by Radix Switch.
if (!globalThis.ResizeObserver) {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

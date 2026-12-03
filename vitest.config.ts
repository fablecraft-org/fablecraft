import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    environment: "happy-dom",
    globals: true,
    css: { include: [/globals\.css/] },
    setupFiles: ["./tests/setup.ts"],
  },
});

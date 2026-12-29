import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  // Relative paths, so the build works from any folder on any static host.
  base: "./",
  // The example designs live next to the engine, which tests them too.
  server: { port: 5180, strictPort: true, fs: { allow: [".."] } },
  test: { environment: "node", include: ["src/**/*.test.ts"] },
});

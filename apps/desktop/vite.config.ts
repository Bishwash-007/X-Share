import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Set by the Tauri CLI when developing on a physical/mobile device.
const host = (globalThis as { process?: { env: Record<string, string | undefined> } }).process?.env
  .TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [react()],
  // Keep Rust errors visible in `tauri dev` output.
  clearScreen: false,
  server: {
    // Tauri expects a fixed port (see src-tauri/tauri.conf.json `devUrl`).
    port: 1420,
    strictPort: true,
    host: host ?? false,
    ...(host ? { hmr: { protocol: "ws", host, port: 1421 } } : {}),
    watch: { ignored: ["**/src-tauri/**"] },
  },
}));

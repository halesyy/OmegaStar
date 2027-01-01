import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import process from "node:process";

// scripts/side-by-side.sh gives each test copy a port of its own, so several can run at once.
const port = Number(process.env.OMEGA_DEV_PORT) || 1420;

export default defineConfig({
  plugins: [react()],
  // The desktop webview loads the bundle from disk.
  build: { chunkSizeWarningLimit: 1000 },
  // Keep Rust diagnostics visible while Vite reloads the frontend.
  clearScreen: false,
  server: {
    port,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
});

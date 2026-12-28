import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import path from "path";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig(async () => ({
  plugins: [react()],
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
    },
  },
  clearScreen: false,
  build: {
    // Keep Vite's warning threshold aligned with the release gate's lazy-chunk
    // budget (scripts/check-build-budget.mjs). The startup bundle has a much
    // tighter budget enforced by that gate; Monaco's editor chunk and language
    // workers are lazy and legitimately large. A future mixed static/dynamic
    // import is a hard failure.
    chunkSizeWarningLimit: 6600,
    rollupOptions: {
      onwarn(warning, defaultHandler) {
        if (warning.message.includes("dynamically imported") && warning.message.includes("statically imported")) {
          throw new Error(`mixed static/dynamic import rejected: ${warning.message}`);
        }
        defaultHandler(warning);
      },
    },
  },
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
}));

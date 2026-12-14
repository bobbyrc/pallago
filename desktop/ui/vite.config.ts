/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { svelteTesting } from "@testing-library/svelte/vite";

export default defineConfig({
  plugins: [svelte(), svelteTesting()],
  // Tauri serves the built files from disk, so asset paths must be relative.
  base: "./",
  server: { port: 5173, strictPort: true, host: "127.0.0.1" },
  // overlay: the widget pages are a second page, served by Pallago's overlay server.
  build: { rollupOptions: { input: { main: "index.html", overlay: "overlay.html" } } },
  test: {
    environment: "jsdom",
    include: ["tests/**/*.test.ts"],
  },
});

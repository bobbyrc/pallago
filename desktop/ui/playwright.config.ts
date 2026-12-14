import { defineConfig, devices } from "@playwright/test";

// E2E_PORT lets a second checkout run the tests while another one's dev server holds 5173.
const port = process.env.E2E_PORT ?? "5173";

export default defineConfig({
  testDir: "e2e",
  fullyParallel: true,
  reporter: process.env.CI ? "list" : "line",
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    ...devices["Desktop Chrome"],
    viewport: { width: 900, height: 588 },
  },
  webServer: { command: `npx vite --port ${port} --strictPort`, url: `http://127.0.0.1:${port}`, reuseExistingServer: !process.env.CI },
});

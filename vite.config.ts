/**
 * Сборка интерфейса и его модульные тесты.
 *
 * Порт постоянный: его же ждёт окно приложения (`devUrl` в `tauri.conf.json`).
 */
import { fileURLToPath } from "node:url";
import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vitest/config";

export default defineConfig({
  clearScreen: false,
  plugins: [vue()],
  resolve: {
    alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
  },
  // Файлы читаются с диска, а не по сети: делить сборку на части незачем. Отдельно
  // лежат только статьи справки: при запуске они не нужны.
  build: { chunkSizeWarningLimit: 1500 },
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.ts", "eslint-rules/**/*.test.js"],
  },
});

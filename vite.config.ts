/**
 * Сборка интерфейса и его модульные тесты.
 *
 * Порт постоянный: его же ждёт окно приложения (`devUrl` в `tauri.conf.json`).
 */
import { fileURLToPath } from "node:url";
import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [vue()],
  resolve: {
    alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
  },
  build: {
    // Файлы читаются с диска, а не по сети: делить сборку на части незачем. Отдельно
    // лежат только статьи справки: при запуске они не нужны.
    chunkSizeWarningLimit: 1500,
    // Встроенный в страницу файл стал бы адресом `data:`, а их запрещает CSP окна.
    assetsInlineLimit: 0,
  },
  // За бэкендом следит cargo: перезагружать из-за него страницу незачем.
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  // Экран очищать нельзя: выше стоят ошибки cargo.
  clearScreen: false,
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.ts", "eslint-rules/**/*.test.js"],
  },
});

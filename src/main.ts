/** Точка входа интерфейса. */
// Тема идёт первой: порядок слоёв CSS задаёт тот файл, который загрузился раньше.
import "./styles/theme.css";
import "./styles/base.css";
import { createPinia } from "pinia";
import { createApp } from "vue";
import App from "./app/App.vue";
import { i18n } from "./shared/i18n";

createApp(App).use(createPinia()).use(i18n).mount("#app");

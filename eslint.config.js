/**
 * Правила для нового интерфейса. Старый код (`src/legacy`) проверяется только
 * на границы слоёв: его не чинят, а заменяют по одному экрану.
 */
import js from "@eslint/js";
import vue from "eslint-plugin-vue";
import ts from "typescript-eslint";
import { layers } from "./eslint-rules/layers.js";

const isLegacy = "src/legacy/**";

export default ts.config(
  { ignores: ["dist/**", "src-tauri/**", "scripts/**", "node_modules/**", ".agents/**", ".claude/**"] },
  { linterOptions: { reportUnusedDisableDirectives: "error" } },
  {
    files: ["src/**/*.{ts,vue}"],
    ignores: [isLegacy],
    extends: [js.configs.recommended, ...ts.configs.strict, ...vue.configs["flat/recommended"]],
    languageOptions: { parserOptions: { parser: ts.parser } },
    rules: {
      // Имена и типы проверяет vue-tsc; правило не знает глобальных имён браузера.
      "no-undef": "off",
      "@typescript-eslint/consistent-type-assertions": ["error", { assertionStyle: "never" }],
      "@typescript-eslint/no-empty-object-type": ["error", { allowInterfaces: "with-single-extends" }],
      "vue/component-api-style": ["error", ["script-setup"]],
      "vue/block-lang": ["error", { script: { lang: "ts" } }],
      "vue/no-undef-components": "error",
      // Расположение атрибутов — вопрос оформления, а не ошибок.
      "vue/max-attributes-per-line": "off",
      "vue/singleline-html-element-content-newline": "off",
      "vue/html-self-closing": ["error", { html: { void: "always", normal: "always", component: "always" } }],
    },
  },
  {
    files: ["src/**/*.{ts,vue}"],
    plugins: { local: { rules: { layers } } },
    rules: { "local/layers": "error" },
  },
  { files: [isLegacy], languageOptions: { parser: ts.parser } },
  { files: ["*.js", "eslint-rules/*.js"], extends: [js.configs.recommended] },
);

<!-- Данные приложения не открылись. Экран называет причину и файл; продолжить работу отсюда нельзя. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { StartupError } from "@/shared/api/models";
import { closeWindow } from "@/shared/api/window";
import AppButton from "@/shared/ui/AppButton.vue";

defineProps<{ error: StartupError }>();
const { t } = useI18n();
</script>

<template>
  <section class="startup-error" role="alert">
    <h1>{{ t(`startup.title.${error.kind}`) }}</h1>
    <p>{{ t(`startup.text.${error.kind}`) }}</p>
    <dl>
      <dt>{{ t("startup.file") }}</dt>
      <dd>{{ error.path }}</dd>
      <template v-if="'detail' in error">
        <dt>{{ t("startup.detail") }}</dt>
        <dd>{{ error.detail }}</dd>
      </template>
    </dl>
    <AppButton variant="primary" @click="closeWindow()">{{ t("startup.close") }}</AppButton>
  </section>
</template>

<style scoped>
@layer components {
  .startup-error {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 14px;
    width: min(620px, calc(100% - 32px));
    margin: min(14vh, 110px) auto 32px;
    padding: 24px;
    border: 1px solid var(--err);
    border-radius: 10px;
    background: var(--panel);
  }

  h1 {
    font-size: 20px;
    font-weight: 600;
  }

  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 6px 14px;
    margin: 0;
  }

  dt {
    color: var(--muted);
  }

  dd {
    min-width: 0;
    margin: 0;
    overflow-wrap: anywhere;
    font-family: var(--mono);
    user-select: text;
  }
}
</style>

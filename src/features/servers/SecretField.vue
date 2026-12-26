<!--
  Секрет сервера: сохранён ли он и что с ним сделать — оставить, заменить,
  удалить. Сам сохранённый секрет сюда не попадает.
-->
<script setup lang="ts">
import { computed, nextTick, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import AppButton from "@/shared/ui/AppButton.vue";
import TextField from "@/shared/ui/TextField.vue";
import type { SecretEntry } from "./server-form";

const { saved, copied, hint = "" } = defineProps<{
  label: string;
  /** Сохранён ли секрет; `null` — хранилище заперто, и это неизвестно. */
  saved: boolean | null;
  /** Оставленный секрет достанется копии от исходного сервера. */
  copied: boolean;
  hint?: string;
  /** Имя поля для проверок интерфейса. */
  field: string;
}>();
const entry = defineModel<SecretEntry>("entry", { required: true });
const { t } = useI18n();
const root = useTemplateRef("root");

/** Секрета нет: поле показано сразу, решать нечего. */
const typing = computed(() => saved === false || entry.value.mode === "set");
const state = computed(() => {
  if (entry.value.mode === "clear") return t("servers.secret.willClear");
  if (saved === null) return t("servers.secret.unknown");
  return t(copied ? "servers.secret.copied" : "servers.secret.saved");
});

/** Введённое в поле и есть решение заменить; пустое поле ничего не меняет. */
const value = computed({
  get: () => entry.value.value,
  set: (text: string) => {
    entry.value = { mode: saved === false && !text ? "keep" : "set", value: text };
  },
});

/** Меняет решение; у замены сразу показывает поле с курсором. */
async function choose(mode: SecretEntry["mode"]): Promise<void> {
  entry.value = { mode, value: mode === "set" ? entry.value.value : "" };
  await nextTick();
  root.value?.querySelector<HTMLElement>(mode === "set" ? "input" : "button")?.focus();
}
</script>

<template>
  <div ref="root" class="secret" :data-server-secret="field">
    <TextField v-if="typing" v-model="value" type="password" autocomplete="new-password" :label="label" :hint="saved === false ? hint : t('servers.secret.emptyKeeps')" />
    <template v-else>
      <span>{{ label }}</span>
      <p class="state" role="status" data-server-form="secret-state">{{ state }}</p>
    </template>
    <div v-if="saved !== false" class="actions">
      <AppButton v-if="entry.mode !== 'set'" data-secret="set" :aria-label="`${t('servers.secret.set')}: ${label}`" @click="choose('set')">{{ t("servers.secret.set") }}</AppButton>
      <AppButton v-if="entry.mode === 'keep'" data-secret="clear" :aria-label="`${t('servers.secret.clear')}: ${label}`" @click="choose('clear')">{{ t("servers.secret.clear") }}</AppButton>
      <AppButton v-else data-secret="keep" :aria-label="`${t('servers.secret.keep')}: ${label}`" @click="choose('keep')">{{ t("servers.secret.keep") }}</AppButton>
    </div>
  </div>
</template>

<style scoped>
@layer components {
  .secret {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .state {
    color: var(--muted);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
}
</style>

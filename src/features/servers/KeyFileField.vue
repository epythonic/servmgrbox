<!--
  Файл закрытого ключа: выбор из `~/.ssh`, путь или окно выбора файла. Говорит,
  что это за файл, но сохранить не мешает: он может лежать на съёмном диске.
-->
<script setup lang="ts">
import { computed, shallowRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import { pickFile } from "@/shared/api/local-files";
import type { KeyFileCheck, SshKey } from "@/shared/api/models";
import { inspectPrivateKey } from "@/shared/api/servers";
import { errorText } from "@/shared/lib/error-text";
import AppButton from "@/shared/ui/AppButton.vue";
import TextField from "@/shared/ui/TextField.vue";
import ChoiceField from "@/shared/ui/ChoiceField.vue";

const { keys, error = "", phraseReady } = defineProps<{
  keys: readonly SshKey[];
  error?: string;
  /** Фраза введена или сохранена: просить её не нужно. */
  phraseReady: boolean;
}>();
const path = defineModel<string>({ required: true });
const { t } = useI18n();
const check = shallowRef<KeyFileCheck | null>(null);
/** Почему системное окно выбора не открылось. */
const pickFailure = shallowRef("");

/** Ключ из `~/.ssh` с таким путём; пусто, если путь другой. */
const listed = computed({
  get: () => keys.find((key) => key.path === path.value)?.path ?? "",
  set: (chosen: string) => { if (chosen) path.value = chosen; },
});
const isGood = computed(() => check.value?.state === "ready" || check.value?.state === "encrypted");

// Путь набирают по буквам: спрашивать о каждой незачем, а ответ о прежнем уже не нужен.
watch(path, (value, _before, onCleanup) => {
  check.value = null;
  if (!value.trim()) return;
  let wanted = true;
  const timer = setTimeout(() => {
    // Подсказка не обязательна: без ответа форма работает так же.
    inspectPrivateKey(value.trim()).then((found) => { if (wanted) check.value = found; }, () => undefined);
  }, 250);
  onCleanup(() => {
    wanted = false;
    clearTimeout(timer);
  });
}, { immediate: true });

/** Открывает системное окно выбора файла. */
async function pick(): Promise<void> {
  pickFailure.value = "";
  try {
    const picked = await pickFile();
    if (picked) path.value = picked;
  } catch (failure) {
    pickFailure.value = errorText(failure);
  }
}
</script>

<template>
  <div class="key-file">
    <ChoiceField v-if="keys.length" v-model="listed" :label="t('servers.key.listed')" data-server-form="keys">
      <option value="">{{ t("servers.key.other") }}</option>
      <option v-for="key in keys" :key="key.path" :value="key.path">{{ key.name }}<template v-if="key.algorithm"> · {{ key.algorithm }}</template></option>
    </ChoiceField>
    <div class="path">
      <TextField v-model="path" :label="t('servers.key.path')" :error="error" data-server-field="keyPath" />
      <AppButton icon="folder" data-server-form="pick-key" @click="pick">{{ t("servers.key.pick") }}</AppButton>
    </div>
    <p v-if="pickFailure" class="bad" role="alert">{{ pickFailure }}</p>
    <p v-if="check" :class="{ bad: !isGood }" role="status" data-server-form="key-state">
      {{ t(`servers.key.state.${check.state}`) }}<template v-if="check.algorithm"> · {{ check.algorithm }}</template>
      <template v-if="check.state === 'encrypted' && !phraseReady"><br />{{ t("servers.key.needsPhrase") }}</template>
    </p>
  </div>
</template>

<style scoped>
@layer components {
  .key-file {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  .path {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: 8px;

    & > .text-field {
      flex: 1 1 260px;
    }
  }

  p {
    color: var(--muted);

    &.bad {
      color: var(--err);
    }
  }
}
</style>

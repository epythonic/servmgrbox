<!--
  Полное описание ресурса, как его печатает программа. Здесь видны и значения
  переменных окружения, поэтому окно открывается только отдельной кнопкой, а
  текст нигде не запоминается.
-->
<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import { useI18n } from "vue-i18n";
import type { ResourceKind } from "@/shared/api/models";
import { cancelRead, runOperation } from "@/shared/api/operations";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { failureLines } from "./actions";

const { serverId, kind, name } = defineProps<{ serverId: string; kind: ResourceKind; name: string }>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();

const text = ref<string | null>(null);
const problem = shallowRef<readonly string[]>([]);
const copied = ref(false);
const slot = `container-description:${serverId}`;
let release: (() => void) | undefined;

onMounted(async () => {
  release = holdNavigation();
  try {
    text.value = await runOperation<string>("inspect_resource", { serverId, kind, name }, { slot, subject: name });
  } catch (error) {
    if (error instanceof OperationCancelledError) emit("close");
    else problem.value = failureLines(error);
  }
});
onBeforeUnmount(() => {
  release?.();
  cancelRead(slot);
});

/** Копирует описание целиком. */
async function copy(): Promise<void> {
  if (text.value === null) return;
  try {
    await navigator.clipboard.writeText(text.value);
    copied.value = true;
  } catch (error) {
    problem.value = failureLines(error);
  }
}
</script>

<template>
  <ModalDialog :label="t('containers.description.title', { name })" data-containers="description" @close="emit('close')">
    <div class="description">
      <h2>{{ t("containers.description.title", { name }) }}</h2>
      <p class="muted">{{ t("containers.description.note") }}</p>
      <div v-if="problem.length" class="problem" role="alert"><p v-for="line in problem" :key="line">{{ line }}</p></div>
      <p v-else-if="text === null" class="muted" role="status">{{ t("containers.reading") }}</p>
      <pre v-if="text !== null" tabindex="0" data-containers="description-text">{{ text }}</pre>
      <div class="actions">
        <AppButton icon="copy" :disabled="text === null" data-containers="copy" @click="copy">{{ t(copied ? "containers.description.copied" : "containers.description.copy") }}</AppButton>
        <AppButton data-containers="close-description" @click="emit('close')">{{ t("containers.description.close") }}</AppButton>
      </div>
    </div>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .description {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-height: 0;
    padding: 20px;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .muted {
    color: var(--muted);
  }

  .problem {
    padding: 10px 12px;
    border-radius: 6px;
    background: var(--err-soft);
    color: var(--err);
    overflow-wrap: anywhere;
  }

  pre {
    flex: 0 1 auto;
    max-height: 55vh;
    min-height: 0;
    margin: 0;
    padding: 10px 12px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--bg);
    font-family: var(--mono);
    font-size: 12px;
    line-height: 1.5;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>

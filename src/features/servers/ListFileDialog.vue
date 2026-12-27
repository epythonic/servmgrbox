<!-- Рамка окон выгрузки и загрузки списка: заголовок, прокрутка содержимого, причина сбоя и кнопки. -->
<script setup lang="ts">
import { onBeforeUnmount, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import type { FailureWords } from "@/shared/lib/credential-failure";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";

const { busy, problem = null } = defineProps<{
  title: string;
  /** Идёт чтение или запись: закрывать окно рано, итог ещё не известен. */
  busy: boolean;
  /** Почему не вышло. */
  problem?: FailureWords | null;
}>();
const emit = defineEmits<{ close: []; submit: [] }>();
defineSlots<{ default: () => unknown; actions: () => unknown }>();
const { t } = useI18n();

let release: (() => void) | undefined;
onMounted(() => { release = holdNavigation(() => busy); });
onBeforeUnmount(() => release?.());

/** Закрывает окно, если ничего не идёт. */
function close(): void {
  if (!busy) emit("close");
}
</script>

<template>
  <ModalDialog sticky :label="title" data-list-file="dialog" @close="close">
    <form class="frame" novalidate @submit.prevent="emit('submit')">
      <header>
        <h2>{{ title }}</h2>
        <AppButton variant="quiet" icon="close" :disabled="busy" :label="t('servers.file.close')" @click="close" />
      </header>
      <div class="content">
        <slot />
      </div>
      <!-- Вне прокрутки: под длинным списком причину сбоя не увидели бы. -->
      <p v-if="problem" class="problem" role="alert" data-list-file="problem">{{ problem.title }}<code v-if="problem.detail">{{ problem.detail }}</code></p>
      <footer><slot name="actions" /></footer>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .frame {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  header {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: space-between;
    padding: 12px 12px 12px 20px;
    border-bottom: 1px solid var(--line);
  }

  h2 {
    font-size: 17px;
    font-weight: 600;
  }

  .content {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-height: 0;
    padding: 20px;
    overflow-y: auto;
    line-height: 1.5;
  }

  .problem {
    flex: none;
    margin: 0 20px 14px;
    padding: 8px 12px;
    border: 1px solid var(--err);
    border-radius: 6px;
    background: var(--err-soft);
    overflow-wrap: anywhere;

    & code {
      display: block;
      font: 12px var(--mono);
      user-select: text;
    }
  }

  footer {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
    padding: 12px 20px;
    border-top: 1px solid var(--line);
  }
}
</style>

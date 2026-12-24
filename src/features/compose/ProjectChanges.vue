<!-- Что изменит применение файлов проекта, или почему его файлы не прочитаны. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ComposeProfile } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import { changeLines, failureLines } from "./actions";

const { profile, started } = defineProps<{
  /** Сведения из файлов; `null`, пока не прочитаны. */
  profile: ComposeProfile | null;
  /** Ошибка чтения файлов как есть. */
  error: unknown;
  /** У проекта есть контейнеры. */
  started: boolean;
  /** Контейнерами проекта можно управлять и без его файлов. */
  byName: boolean;
}>();
const emit = defineEmits<{ retry: [] }>();
const { t } = useI18n();
const lines = computed(() => (profile ? changeLines(profile.changes, started) : []));
</script>

<template>
  <div v-if="error" class="note failed" role="alert" data-compose="broken">
    <strong>{{ t("compose.changes.broken") }}</strong>
    <p v-for="line in failureLines(error)" :key="line">{{ line }}</p>
    <p v-if="started && byName">{{ t("compose.changes.byName") }}</p>
    <AppButton icon="refresh" data-compose="retry-profile" @click="emit('retry')">{{ t("list.retry") }}</AppButton>
  </div>
  <p v-else-if="!profile" class="muted" role="status" data-compose="reading-profile">{{ t("compose.changes.reading") }}</p>
  <div v-else-if="lines.length" class="note" data-compose="changes"><p v-for="line in lines" :key="line">{{ line }}</p></div>
  <p v-else class="muted" data-compose="changes">{{ t("compose.changes.none") }}</p>
</template>

<style scoped>
@layer components {
  .note {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    padding: 10px 12px;
    border: 1px solid var(--warn);
    border-radius: 8px;
    background: var(--warn-soft);
    overflow-wrap: anywhere;
    white-space: pre-wrap;

    &.failed {
      border-color: var(--err);
      background: var(--err-soft);
    }
  }

  .muted {
    color: var(--muted);
  }
}
</style>

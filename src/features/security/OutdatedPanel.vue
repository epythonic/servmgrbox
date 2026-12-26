<!--
  Программы, которые работают со старыми файлами: исправление установлено, но на
  них не действует. Сам экран ничего не перезапускает: у «Служб» есть проверки.
-->
<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { OutdatedPrograms } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { errorText } from "@/shared/lib/error-text";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { filesText, orderedPrograms, pageSize } from "./security";

const { outdated, readAt, error } = defineProps<{
  /** `null`, пока не прочитано ни разу. */
  outdated: OutdatedPrograms | null;
  readAt: number | null;
  reading: boolean;
  error: unknown;
}>();
const emit = defineEmits<{ again: []; service: [name: string] }>();
const { t } = useI18n();
const format = useFormatters();

const programs = computed(() => (outdated ? orderedPrograms(outdated) : []));
/** Сколько строк показано. */
const shown = ref(pageSize);
/** Почему список неполон; `null`, если прочитано всё. */
const gap = computed(() => {
  if (!outdated) return null;
  if (outdated.gap) return { text: t(`security.outdated.gap.${outdated.gap.reason}`), detail: outdated.gap.detail };
  return outdated.complete ? null : { text: t("security.outdated.gap.partly"), detail: "" };
});
</script>

<template>
  <PanelBox :title="t('security.outdated.title')" data-security="outdated">
    <template #actions>
      <div class="buttons">
        <span v-if="readAt" class="muted">{{ t("security.outdated.readAt", { time: format.time(readAt) }) }}</span>
        <AppButton icon="refresh" :disabled="reading" data-security="outdated-again" @click="emit('again')">{{ t("security.outdated.again") }}</AppButton>
      </div>
    </template>
    <FailureReason v-if="error" :error="errorText(error)" :title="t('security.outdated.failed')" data-security="outdated-failed" />
    <p v-if="!outdated && !error" class="muted" role="status">{{ t("security.outdated.reading") }}</p>
    <div v-if="gap" class="gap" role="status" data-security="gap">
      <p>{{ gap.text }}</p>
      <p v-if="gap.detail" class="muted">{{ t("operations.serverMessage") }}: {{ gap.detail }}</p>
    </div>
    <template v-if="programs.length">
      <p>{{ t("security.outdated.text") }}</p>
      <ul>
        <li v-for="program in programs.slice(0, shown)" :key="`${program.owner.kind} ${program.owner.kind === 'service' ? program.owner.unit.name : ''} ${program.name}`" :data-security-program="program.name">
          <div class="words">
            <p>
              <strong>{{ program.owner.kind === "service" ? program.owner.unit.name : program.name }}</strong>
              <span class="muted">{{ t(program.owner.kind === "service" ? "security.outdated.processes" : "security.outdated.count", { name: program.name, count: format.number(program.processes) }, program.processes) }}</span>
            </p>
            <p v-if="program.owner.kind !== 'service'">{{ t(`security.outdated.owner.${program.owner.kind}`) }}</p>
            <p v-else-if="program.owner.unit.user">{{ t("security.outdated.owner.userService") }}</p>
            <p class="muted">{{ filesText(program) }}</p>
          </div>
          <AppButton v-if="program.owner.kind === 'service' && !program.owner.unit.user" data-security="to-service" @click="emit('service', program.owner.unit.name)">{{ t("security.outdated.openService") }}</AppButton>
        </li>
      </ul>
      <AppButton v-if="programs.length > shown" class="more" data-security="more-programs" @click="shown += pageSize">{{ t("security.fixes.more", { count: format.number(programs.length - shown) }) }}</AppButton>
    </template>
    <p v-else-if="outdated && !gap" class="muted" role="status" data-security="no-outdated">{{ t("security.outdated.none") }}</p>
    <p v-else-if="outdated" class="muted" role="status" data-security="none-seen">{{ t("security.outdated.noneSeen") }}</p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .buttons {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .muted {
    color: var(--muted);
  }

  .gap {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--info-soft);
    overflow-wrap: anywhere;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 12px;
    padding: 8px 0;
    border-bottom: 1px solid var(--line);
  }

  .words {
    display: flex;
    flex: 1 1 260px;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    overflow-wrap: anywhere;

    & strong {
      margin-right: 8px;
      font-weight: 600;
    }
  }

  .more {
    align-self: flex-start;
  }
}
</style>

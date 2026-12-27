<!-- Заполнение формы из записи `~/.ssh/config`. О том, чего приложение не прочитало, говорит здесь же. -->
<script setup lang="ts">
import { computed, ref, shallowRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { SshConfigEntry } from "@/shared/api/models";
import ChoiceField from "@/shared/ui/ChoiceField.vue";
import { applyEntry, possibleJumps, undoEntry, type ImportNotes, type ImportTrace, type ServerFields } from "./server-form";
import { useServers } from "./store";

const { entries, serverId } = defineProps<{ entries: readonly SshConfigEntry[]; serverId: string }>();
const fields = defineModel<ServerFields>("fields", { required: true });
const { t } = useI18n();
const servers = useServers();
const chosen = ref("");
const notes = shallowRef<ImportNotes | null>(null);
const possible = computed(() => possibleJumps(servers.list, serverId));

/** Что подставила выбранная запись. */
let trace: ImportTrace | null = null;
watch(chosen, (alias) => {
  if (trace) undoEntry(fields.value, trace);
  const entry = entries.find((item) => item.alias === alias);
  const applied = entry ? applyEntry(fields.value, entry, possible.value) : null;
  trace = applied?.trace ?? null;
  notes.value = applied?.notes ?? null;
});

/** Имя записи и адрес, если он другой. */
function describe({ alias, host }: SshConfigEntry): string {
  return host === alias ? alias : `${alias} · ${host}`;
}
</script>

<template>
  <ChoiceField v-model="chosen" :label="t('servers.form.import')" data-server-form="import">
    <option value="">{{ t("servers.form.importChoose") }}</option>
    <option v-for="entry in entries" :key="entry.alias" :value="entry.alias">{{ describe(entry) }}</option>
    <template #note>
      <p v-if="notes?.partial" data-server-form="import-partial">{{ t("servers.form.importPartial") }}</p>
      <p v-if="notes?.missingJump" class="warning" data-server-form="import-jump">{{ t("servers.form.importJump", { name: notes.missingJump }) }}</p>
      <p v-if="notes?.severalJumps">{{ t("servers.form.importSeveral") }}</p>
    </template>
  </ChoiceField>
</template>

<style scoped>
@layer components {
  .warning {
    color: var(--text);
  }
}
</style>

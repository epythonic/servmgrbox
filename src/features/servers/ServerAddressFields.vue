<!-- Как называется сервер, где он и через кого к нему подключаться. -->
<script setup lang="ts">
import { computed, useId } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerField, ServerProfile } from "@/shared/api/models";
import TextField from "@/shared/ui/TextField.vue";
import ChoiceField from "@/shared/ui/ChoiceField.vue";
import FormSection from "./FormSection.vue";
import { possibleJumps, routeTo, type ServerFields } from "./server-form";
import { useServers } from "./store";

const { errors, serverId } = defineProps<{ errors: Partial<Record<ServerField, string>>; serverId: string }>();
const fields = defineModel<ServerFields>("fields", { required: true });
const emit = defineEmits<{ touched: [field: ServerField] }>();
const { t } = useI18n();
const servers = useServers();
const groupsId = useId();
const groups = computed(() => [...new Set(servers.list.flatMap(({ groupName }) => (groupName ? [groupName] : [])))].sort((left, right) => left.localeCompare(right)));
const jumps = computed(() => possibleJumps(servers.list, serverId));

/** Весь путь через этот промежуточный сервер. */
function route(jump: ServerProfile): string {
  return routeTo(servers.list, jump.id).map(({ name }) => name).join(" → ");
}
</script>

<template>
  <FormSection :title="t('servers.form.connection')">
    <div class="grid">
      <TextField v-model="fields.name" autofocus :label="t('servers.form.name')" :error="errors.name" data-server-field="name" @input="emit('touched', 'name')" />
      <TextField v-model="fields.groupName" :list="groupsId" :label="t('servers.form.group')" data-server-field="group" />
      <datalist :id="groupsId"><option v-for="group in groups" :key="group" :value="group" /></datalist>
      <TextField v-model="fields.host" class="mono" :label="t('servers.form.host')" :error="errors.host" data-server-field="host" @input="emit('touched', 'host')" />
      <TextField v-model="fields.port" class="mono" inputmode="numeric" :label="t('servers.form.port')" :error="errors.port" data-server-field="port" @input="emit('touched', 'port')" />
      <TextField v-model="fields.username" class="mono" :label="t('servers.form.username')" :error="errors.username" data-server-field="username" @input="emit('touched', 'username')" />
      <ChoiceField v-if="jumps.length || fields.jumpHostId" v-model="fields.jumpHostId" :label="t('servers.form.jump')" :error="errors.jumpHost" data-server-field="jump" @change="emit('touched', 'jumpHost')">
        <option value="">{{ t("servers.form.direct") }}</option>
        <option v-for="jump in jumps" :key="jump.id" :value="jump.id">{{ route(jump) }}</option>
      </ChoiceField>
    </div>
  </FormSection>
</template>

<style scoped>
@layer components {
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(240px, 100%), 1fr));
    gap: 12px 16px;
  }
}
</style>

<!-- Выгрузка списка серверов в зашифрованный файл. Место спрашивает система, когда пароль уже годится. -->
<script setup lang="ts">
import { ref, shallowRef } from "vue";
import { useI18n } from "vue-i18n";
import { pickSaveTarget } from "@/shared/api/local-files";
import { exportServerList } from "@/shared/api/servers";
import type { FailureWords } from "@/shared/lib/credential-failure";
import { newPasswordProblem } from "@/shared/lib/master-password";
import { describeServerListError } from "@/shared/lib/server-list-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import TextField from "@/shared/ui/TextField.vue";
import { listFileName } from "./list-file";
import ListFileDialog from "./ListFileDialog.vue";
import { useServers } from "./store";

const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const servers = useServers();
const password = ref("");
const repeated = ref("");
/** Чем плох пароль; правило то же, что у мастер-пароля. */
const wrong = ref<ReturnType<typeof newPasswordProblem>>(null);
const busy = ref(false);
const problem = shallowRef<FailureWords | null>(null);
/** Готовый файл; `null`, пока его нет. */
const saved = shallowRef<{ path: string; count: number } | null>(null);

/** Проверяет пароль, спрашивает место и сохраняет. Без места всё остаётся как было. */
async function submit(): Promise<void> {
  if (saved.value) { emit("close"); return; }
  if (busy.value) return;
  problem.value = null;
  wrong.value = newPasswordProblem(password.value, repeated.value);
  if (wrong.value) return;
  busy.value = true;
  try {
    const path = await pickSaveTarget(listFileName(new Date()));
    if (path !== null) saved.value = { path, count: await exportServerList(path, password.value) };
  } catch (error) {
    problem.value = describeServerListError(error);
  }
  busy.value = false;
}
</script>

<template>
  <ListFileDialog :title="t('servers.file.exportTitle')" :busy="busy" :problem="problem" @close="emit('close')" @submit="submit">
    <template v-if="saved">
      <p role="status" data-list-file="exported">{{ t("servers.file.exported", { count: saved.count }, saved.count) }}</p>
      <code class="path">{{ saved.path }}</code>
      <p class="muted">{{ t("servers.file.exportedAdvice") }}</p>
    </template>
    <template v-else>
      <p>{{ t("servers.file.exportWhat", { count: servers.list.length }, servers.list.length) }}</p>
      <p data-list-file="secrets">{{ t("servers.file.exportSecrets") }}</p>
      <TextField v-model="password" type="password" autofocus autocomplete="new-password" :readonly="busy" :label="t('servers.file.password')" :hint="t('servers.file.exportHint')" :error="wrong === 'tooShort' ? t('servers.file.failure.tooShort') : ''" data-list-file="password" />
      <TextField v-model="repeated" type="password" autocomplete="new-password" :readonly="busy" :label="t('servers.file.repeat')" :error="wrong === 'mismatch' ? t('vault.failure.mismatch') : ''" data-list-file="repeat" />
    </template>
    <template #actions>
      <AppButton v-if="saved" type="submit" variant="primary" data-list-file="done">{{ t("servers.file.done") }}</AppButton>
      <template v-else>
        <AppButton :disabled="busy" data-list-file="cancel" @click="emit('close')">{{ t("servers.file.cancel") }}</AppButton>
        <AppButton type="submit" variant="primary" :disabled="busy" data-list-file="submit">{{ t("servers.file.exportSubmit") }}</AppButton>
      </template>
    </template>
  </ListFileDialog>
</template>

<style scoped>
@layer components {
  .path {
    font: 13px var(--mono);
    overflow-wrap: anywhere;
    user-select: text;
  }

  .muted {
    color: var(--muted);
  }
}
</style>

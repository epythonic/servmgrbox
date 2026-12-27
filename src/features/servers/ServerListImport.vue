<!--
  Загрузка списка серверов: файл, пароль, показ того, что в файле, и согласие.
  До согласия список не меняется, а имеющиеся серверы не меняются и после него.
-->
<script setup lang="ts">
import { computed, nextTick, onMounted, ref, shallowRef, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import type { KnownListServer, ServerListPreview } from "@/shared/api/models";
import { pickFile } from "@/shared/api/local-files";
import { checkServerList, importServerList, previewServerList } from "@/shared/api/servers";
import { useFormatters } from "@/shared/i18n/format";
import type { FailureWords } from "@/shared/lib/credential-failure";
import { describeServerListError, isListRefusal } from "@/shared/lib/server-list-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import TextField from "@/shared/ui/TextField.vue";
import { refusalOf } from "./list-file";
import ListFileDialog from "./ListFileDialog.vue";
import ServerListPart from "./ServerListPart.vue";
import { useServers } from "./store";

const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const format = useFormatters();
const servers = useServers();
const root = useTemplateRef("root");
const path = ref("");
/** Файл похож на список серверов: можно спрашивать пароль. */
const recognised = ref(false);
const password = ref("");
/** Почему файл этим паролем не открылся. */
const refused = ref("");
const preview = shallowRef<ServerListPreview | null>(null);
/** Сколько серверов добавлено; `null`, пока загрузки не было. */
const added = ref<number | null>(null);
const busy = ref(false);
/** Открыто системное окно выбора: читать ещё нечего. */
const picking = ref(false);
const problem = shallowRef<FailureWords | null>(null);
/** Что делает главная кнопка; `null` — её нет. */
const next = computed(() => {
  if (added.value !== null) return null;
  if (preview.value) return preview.value.added.length ? "import" : null;
  return recognised.value ? "show" : null;
});

/** Ждёт одно действие и показывает, почему оно не вышло. */
async function perform(action: () => Promise<void>): Promise<void> {
  if (busy.value) return;
  busy.value = true;
  problem.value = null;
  refused.value = "";
  try {
    await action();
  } catch (error) {
    if (isListRefusal(error, "notOpened") && recognised.value) refused.value = describeServerListError(error).title;
    else problem.value = describeServerListError(error);
    // Показанное относилось к прежнему файлу.
    if (isListRefusal(error, "changed")) preview.value = null;
  }
  busy.value = false;
  if (next.value === "show") {
    await nextTick();
    root.value?.querySelector<HTMLInputElement>("input")?.focus();
  }
}

/** Спрашивает файл. Отказ выбрать в самом начале закрывает окно, а потом оставляет прежний файл. */
async function choose(): Promise<void> {
  if (busy.value) return;
  let picked: string | null = null;
  busy.value = true;
  picking.value = true;
  try {
    picked = await pickFile();
  } catch (error) {
    problem.value = describeServerListError(error);
  }
  busy.value = false;
  picking.value = false;
  if (picked !== null) await open(picked);
  else if (!path.value && !problem.value) emit("close");
}
onMounted(choose);

/** Берёт выбранный файл вместо прежнего и узнаёт, список ли это. */
function open(picked: string): Promise<void> {
  return perform(async () => {
    path.value = picked;
    recognised.value = false;
    password.value = "";
    preview.value = null;
    await checkServerList(picked);
    recognised.value = true;
  });
}

/** Показывает содержимое, а потом добавляет показанное. */
function submit(): Promise<void> {
  return perform(async () => {
    if (next.value === "show") {
      preview.value = await previewServerList(path.value, password.value);
    } else if (next.value === "import" && preview.value) {
      added.value = await importServerList(path.value, password.value, preview.value.fingerprint);
      password.value = "";
      await servers.load();
    }
  });
}

/** Что сказать об уже имеющемся сервере. */
function noteOf({ name, nameHere, differs }: KnownListServer): string {
  return [nameHere === name ? "" : t("servers.file.nameHere", { name: nameHere }), differs ? t("servers.file.differs") : ""].filter(Boolean).join("; ");
}
</script>

<template>
  <ListFileDialog :title="t('servers.file.importTitle')" :busy="busy" :problem="problem" @close="emit('close')" @submit="submit">
    <div ref="root" class="steps">
      <template v-if="added !== null">
        <p role="status" data-list-file="imported">{{ t("servers.file.imported", { count: added }, added) }}</p>
        <p>{{ t("servers.file.importedAdvice") }}</p>
      </template>
      <template v-else>
        <code v-if="path" class="path" data-list-file="path">{{ path }}</code>
        <p v-if="busy && !picking && !recognised" role="status">{{ t("servers.file.reading") }}</p>
        <TextField v-if="recognised && !preview" v-model="password" type="password" autocomplete="off" :readonly="busy" :label="t('servers.file.password')" :error="refused" data-list-file="password" />
        <div v-if="preview" class="steps" data-list-file="preview">
          <p>{{ t("servers.file.from", { day: format.day(preview.exportedOn) }) }}</p>
          <p v-if="!preview.added.length" role="status" data-list-file="nothing">{{ t(preview.refused.length ? "servers.file.nothingFits" : "servers.file.nothing") }}</p>
          <ServerListPart v-if="preview.added.length" :title="t('servers.file.added', { count: preview.added.length }, preview.added.length)" :rows="preview.added" data-list-file="added" />
          <ServerListPart v-if="preview.refused.length" :title="t('servers.file.refused', { count: preview.refused.length })" :rows="preview.refused" :note="refusalOf" data-list-file="refused" />
          <ServerListPart v-if="preview.known.length" :title="t('servers.file.known', { count: preview.known.length }, preview.known.length)" :rows="preview.known" :note="noteOf" data-list-file="known" />
        </div>
      </template>
    </div>
    <template #actions>
      <AppButton v-if="added === null" :disabled="busy" data-list-file="another" @click="choose">{{ t("servers.file.another") }}</AppButton>
      <AppButton :variant="next ? 'plain' : 'primary'" :disabled="busy" data-list-file="cancel" @click="emit('close')">{{ added === null ? t("servers.file.cancel") : t("servers.file.done") }}</AppButton>
      <AppButton v-if="next" type="submit" variant="primary" :disabled="busy" data-list-file="submit">{{ next === "import" && preview ? t("servers.file.submit", { count: preview.added.length }, preview.added.length) : t("servers.file.show") }}</AppButton>
    </template>
  </ListFileDialog>
</template>

<style scoped>
@layer components {
  .steps {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .path {
    color: var(--muted);
    font: 13px var(--mono);
    overflow-wrap: anywhere;
  }
}
</style>

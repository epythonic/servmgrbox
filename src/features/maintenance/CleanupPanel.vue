<!--
  Готовые очистки: сколько занимает каждая, вопрос с тем, что будет удалено, и
  сколько места освободилось. Размеры читаются по просьбе.
-->
<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { CleanupJob } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { describeCleanupFailure } from "@/shared/lib/cleanup-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction } from "@/shared/ui/confirm";
import FailureReason from "@/shared/ui/FailureReason.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { useCleanup } from "./cleanup-store";
import CleanupRow from "./CleanupRow.vue";
import { hasCleanups, keptSizes } from "./maintenance";

const { serverId } = defineProps<{ serverId: string }>();
const emit = defineEmits<{ disk: [] }>();
const { t } = useI18n();
const format = useFormatters();
const store = useCleanup();

const view = computed(() => store.viewOf(serverId));
const sizes = computed(() => view.value.sizes);
const failure = computed(() => describeCleanupFailure(view.value.error));
/** Сколько журнала оставить, мегабайт. */
const kept = ref(200);

/** Почему файлы пакетов чистить нечем; `null`, если есть чем или пакетов нет. */
const packagesNote = computed(() => {
  if (!sizes.value || sizes.value.packagesBytes !== null || !sizes.value.manager) return null;
  const { manager } = sizes.value;
  return manager === "apt" || manager === "apk" ? t("maintenance.cleanup.packages.notStored") : t("maintenance.cleanup.packages.unsupported", { manager });
});
/** Остатки образов словами: число и размер кэша, если они известны. */
const leftovers = computed(() => {
  const found = sizes.value?.containers;
  if (!found) return "";
  const images = found.images === null ? t("maintenance.cleanup.containers.imagesUnknown") : t("maintenance.cleanup.containers.images", { count: format.number(found.images) }, found.images);
  return [images, ...(found.buildCache ? [t("maintenance.cleanup.containers.cache", { size: found.buildCache })] : [])].join(", ");
});

/** Спрашивает и выполняет очистку. */
async function clean(job: CleanupJob): Promise<void> {
  const text = {
    journal: [t("maintenance.cleanup.journal.answer", { size: t("maintenance.cleanup.megabytes", { count: kept.value }) })],
    packages: [t("maintenance.cleanup.packages.answer")],
    containers: [
      t("maintenance.cleanup.containers.answer"),
      ...(sizes.value?.containers?.program === "docker" ? [t("maintenance.cleanup.containers.answerCache")] : []),
      t("maintenance.cleanup.containers.stays"),
    ],
  }[job.kind];
  const agreed = await confirmAction({ title: t(`maintenance.cleanup.${job.kind}.question`), text, confirmLabel: t("maintenance.cleanup.submit"), cancelLabel: t("maintenance.cleanup.cancel") });
  if (agreed) await store.clean(serverId, job);
}
</script>

<template>
  <PanelBox :title="t('maintenance.cleanup.title')" data-maintenance="cleanup">
    <template #actions>
      <div class="buttons">
        <AppButton data-maintenance="to-disk" @click="emit('disk')">{{ t("maintenance.toDisk") }}</AppButton>
        <AppButton icon="refresh" :disabled="view.reading || view.running !== null" data-maintenance="read-sizes" @click="store.read(serverId)">{{ t(sizes ? "maintenance.cleanup.again" : "maintenance.cleanup.read") }}</AppButton>
      </div>
    </template>
    <p v-if="view.reading" class="muted" role="status" data-maintenance="sizes-reading">{{ t("maintenance.cleanup.reading") }}</p>
    <FailureReason v-if="view.error !== null" :error="failure.detail" :title="failure.coded ? t(failure.key) : t('maintenance.cleanup.failed')" data-maintenance="sizes-failed" />
    <template v-if="sizes && view.readAt">
      <p v-if="sizes.gap" class="warn" data-maintenance="sizes-gap">{{ t(`maintenance.cleanup.gap.${sizes.gap.reason}`) }} {{ sizes.gap.detail }}</p>
      <CleanupRow v-if="sizes.journalBytes !== null" kind="journal" :taken="t('maintenance.cleanup.taken', { size: format.bytes(sizes.journalBytes) })" :running="view.running" :result="view.results.get('journal') ?? null" @clean="clean({ kind: 'journal', keepMegabytes: kept })">
        <label class="keep">
          <span>{{ t("maintenance.cleanup.keep") }}</span>
          <select v-model="kept" :disabled="view.running !== null" data-maintenance="keep">
            <option v-for="size in keptSizes" :key="size" :value="size">{{ t("maintenance.cleanup.megabytes", { count: size }) }}</option>
          </select>
        </label>
      </CleanupRow>
      <CleanupRow v-if="sizes.packagesBytes !== null" kind="packages" :taken="t('maintenance.cleanup.taken', { size: format.bytes(sizes.packagesBytes) })" :running="view.running" :result="view.results.get('packages') ?? null" @clean="clean({ kind: 'packages' })" />
      <p v-else-if="packagesNote" class="muted" data-maintenance="packages-note">{{ packagesNote }}</p>
      <CleanupRow v-if="sizes.containers" kind="containers" :taken="leftovers" :running="view.running" :result="view.results.get('containers') ?? null" @clean="clean({ kind: 'containers' })" />
      <p v-else-if="sizes.containersClosed" class="warn" data-maintenance="containers-closed">{{ t("maintenance.cleanup.containers.closed") }}</p>
      <FailureReason v-else-if="sizes.containersDetail" :error="sizes.containersDetail" :title="t('maintenance.cleanup.containers.silent')" data-maintenance="containers-silent" />
      <p v-if="!hasCleanups(sizes)" class="muted" data-maintenance="no-cleanups">{{ t("maintenance.cleanup.nothing") }}</p>
      <p class="muted">{{ t("maintenance.cleanup.when", { time: format.time(view.readAt) }) }}</p>
    </template>
    <p v-else-if="!view.reading && view.error === null" class="muted" data-maintenance="sizes-invite">{{ t("maintenance.cleanup.invite") }}</p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .muted {
    color: var(--muted);
  }

  .warn {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
    overflow-wrap: anywhere;
  }

  .keep {
    display: flex;
    align-items: center;
    gap: 8px;

    & select {
      min-height: 30px;
      padding: 0 8px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
    }
  }
}
</style>

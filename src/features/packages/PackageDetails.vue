<!-- Выбранный пакет: что с ним можно сделать и сведения о нём с сервера. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { PackageChange, PackageDetails } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { describePackageFailure } from "@/shared/lib/package-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import { changesOf, type PackageRow } from "./packages";

const { row, details, error } = defineProps<{
  row: PackageRow;
  /** Сведения; `null`, пока не прочитаны. */
  details: PackageDetails | null;
  /** Ошибка их чтения как есть. */
  error: unknown;
  /** Идёт другая работа с пакетами: новую начинать нельзя. */
  occupied: boolean;
}>();
const emit = defineEmits<{ change: [change: PackageChange]; clear: [] }>();
const { t } = useI18n();
const format = useFormatters();

const failure = computed(() => describePackageFailure(error));
/** Ошибка чтения сведений словами; `null`, если её нет. */
const problem = computed(() => {
  if (!error) return null;
  return failure.value.coded ? t(failure.value.key, failure.value.params) : [t("packages.details.failed"), failure.value.detail].filter(Boolean).join(". ");
});
const facts = computed(() => {
  const { installed } = row;
  return [
    { id: "version", value: installed?.version ?? details?.version },
    { id: "newVersion", value: installed?.upgrade?.version },
    { id: "architecture", value: installed?.architecture },
    { id: "size", value: details?.installedBytes ? format.bytes(details.installedBytes) : "" },
    { id: "homepage", value: details?.homepage },
    { id: "depends", value: details?.depends.join(", ") },
    { id: "description", value: details?.description ?? row.description },
  ].flatMap(({ id, value }) => (value ? [{ id, value, label: t(`packages.details.${id}`) }] : []));
});
</script>

<template>
  <div class="selection" data-packages="selection">
    <div class="line" role="toolbar" :aria-label="t('packages.details.selected', { name: row.name })">
      <strong class="name" :title="row.name" data-packages="selected">{{ row.name }}</strong>
      <AppButton v-for="change in changesOf(row)" :key="change.kind" :variant="change.kind === 'remove' ? 'plain' : 'primary'" :disabled="occupied" :data-packages-change="change.kind" @click="emit('change', change)">{{ t(`packages.plan.submit.${change.kind}`) }}</AppButton>
      <AppButton variant="quiet" icon="close" :label="t('packages.details.clear')" data-packages="clear" @click="emit('clear')" />
    </div>
    <p v-if="row.installed?.held" class="note" data-packages="held-note">{{ t("packages.details.heldNote") }}</p>
    <p v-if="problem" class="problem" role="alert" data-packages="details-failed">{{ problem }}</p>
    <p v-else-if="!details" class="muted" role="status" data-packages="details-reading">{{ t("packages.details.reading") }}</p>
    <dl class="facts" data-packages="facts">
      <template v-for="fact in facts" :key="fact.id">
        <dt>{{ fact.label }}</dt>
        <dd :data-packages-fact="fact.id">{{ fact.value }}</dd>
      </template>
    </dl>
  </div>
</template>

<style scoped>
@layer components {
  .selection {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 6px;
    align-self: stretch;
    min-width: 0;
    max-height: 32vh;
    padding: 8px 12px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--sel);
    overflow-wrap: anywhere;
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .name {
    flex: 1 1 80px;
    min-width: 0;
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .muted {
    color: var(--muted);
  }

  .problem {
    color: var(--err);
  }

  .facts {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 4px 12px;

    & dt {
      color: var(--muted);
    }

    & dd {
      user-select: text;
      white-space: pre-wrap;
    }
  }
}
</style>

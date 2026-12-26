<!--
  Выбранная файловая система: что с ней не так, где ещё она подключена и кнопка
  измерения. Измерять можно любое место: на btrfs каждое показывает свой подтом.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { FileSystem } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { fullPercent, troublesOf } from "@/shared/lib/file-systems";
import AppButton from "@/shared/ui/AppButton.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { placesOf } from "./disk";
import type { Measuring } from "./store";

const { system, place, measuring } = defineProps<{
  system: FileSystem;
  /** Выбранное место подключения. */
  place: string;
  /** Это место уже измерено. */
  measured: boolean;
  measuring: Measuring | null;
}>();
const emit = defineEmits<{ choose: [place: string]; measure: []; cancel: [] }>();
const { t } = useI18n();
const format = useFormatters();

const places = computed(() => placesOf(system));
/** Что требует внимания, словами. */
const warnings = computed(() => troublesOf(system).map((trouble) => ({
  silent: t("disk.silentText"),
  space: t("disk.nearlyFull", { percent: format.percent(fullPercent) }),
  inodes: t("disk.inodesFull"),
})[trouble]));
/** Файлы в памяти измерять незачем, а молчащая папка не ответит и обходу. */
const measurable = computed(() => !system.silent && (system.kind !== "memory" || system.mount === "/"));
</script>

<template>
  <PanelBox :title="place" data-disk="details">
    <template v-if="measurable" #actions>
      <AppButton v-if="measuring" icon="close" data-disk="cancel" @click="emit('cancel')">{{ t("disk.cancel") }}</AppButton>
      <AppButton v-else variant="primary" icon="search" data-disk="measure" @click="emit('measure')">{{ measured ? t("disk.again") : t("disk.measure") }}</AppButton>
    </template>
    <p v-for="warning in warnings" :key="warning" class="warning" data-disk="warning">{{ warning }}</p>
    <p class="muted source">{{ t(`disk.kinds.${system.kind}`, { type: system.fileSystem }) }} · {{ system.source }}</p>
    <p v-if="!system.space && !system.silent" class="muted">{{ t("disk.noSize") }}</p>
    <p v-if="system.space?.reservedBytes" class="muted" data-disk="reserved">{{ t("disk.reserved", { size: format.bytes(system.space.reservedBytes) }) }}</p>
    <div v-if="places.length > 1" class="places" role="group" :aria-label="t('disk.places')" data-disk="places">
      <span class="muted">{{ t("disk.places") }}</span>
      <AppButton v-for="one in places" :key="one" :pressed="one === place" :data-disk-place="one" @click="emit('choose', one)">{{ one }}</AppButton>
    </div>
    <p v-if="!measurable && system.kind === 'memory'" class="muted">{{ t("disk.memoryNote") }}</p>
    <p v-if="measurable && system.kind === 'network'" class="muted">{{ t("disk.networkNote") }}</p>
    <p v-if="measuring" class="progress" role="status" data-disk="measuring">{{ t("disk.measuring", { folder: measuring.folder }) }}</p>
    <p v-else-if="measurable && !measured" class="muted" data-disk="invite">{{ t("disk.invite") }}</p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  .source {
    overflow-wrap: anywhere;
  }

  .warning {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
  }

  .progress {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--info-soft);
    overflow-wrap: anywhere;
  }

  .places {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;

    .app-button {
      max-width: 100%;
      overflow: hidden;
      font-family: var(--mono);
      font-size: 13px;
    }
  }
}
</style>

<!--
  Что мешает работать с пакетами или требует внимания: сервер занят, прошлая
  установка оборвана, нужна перезагрузка. Пусто, если говорить не о чем.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { PackageState } from "@/shared/api/models";
import { rebootText } from "@/shared/lib/reboot-need";
import AppButton from "@/shared/ui/AppButton.vue";
import { changeTitle, listNames } from "./packages";
import type { PlannedChange } from "./store";

const { packages, awaited, occupied, planning } = defineProps<{
  packages: PackageState;
  /** Изменение, которое сервер продолжает без приложения. */
  awaited: PlannedChange | null;
  occupied: boolean;
  /** Сервер составляет план. */
  planning: boolean;
}>();
const emit = defineEmits<{ finish: []; maintenance: [] }>();
const { t } = useI18n();

/** Кто работает с пакетами или почему это неизвестно. */
const work = computed(() => {
  if (awaited) return t("packages.work.awaited", { change: changeTitle(awaited.change) });
  if (packages.work.status === "unknown") return t("packages.work.unknown");
  if (packages.work.status === "idle") return null;
  const { program } = packages.work;
  return program ? t("packages.work.busy", { program }) : t("packages.work.busyUnnamed");
});
/** Что известно о прерванной работе: если занятость не видна, она может и идти. */
const cut = computed(() => {
  if (packages.work.status === "unknown") return t("packages.work.interruptedOrGoing");
  return packages.interrupted ? t("packages.work.interrupted") : "";
});
/** Почему нужна перезагрузка. */
const reboot = computed(() => rebootText(packages.reboot));
/** Есть что доводить до конца. */
const broken = computed(() => packages.interrupted || packages.unfinished.length > 0);
</script>

<template>
  <p v-if="planning" class="note" role="status" data-packages="planning">{{ t("packages.work.planning") }}</p>
  <p v-if="work" class="note" role="status" data-packages="work">{{ work }}</p>
  <div v-if="broken" class="note warn" role="status" data-packages="broken">
    <p>{{ cut }} {{ packages.unfinished.length ? t("packages.work.unfinished", { names: listNames(packages.unfinished) }) : "" }}</p>
    <AppButton :disabled="occupied" data-packages="finish" @click="emit('finish')">{{ t("packages.work.finish") }}</AppButton>
  </div>
  <div v-if="packages.reboot.state === 'needed'" class="note warn" role="status" data-packages="reboot">
    <p>{{ t(`rebootNeed.${reboot.key}`, reboot.params) }}</p>
    <AppButton data-packages="to-maintenance" @click="emit('maintenance')">{{ t("rebootNeed.open") }}</AppButton>
  </div>
</template>

<style scoped>
@layer components {
  .note {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--info-soft);
    overflow-wrap: anywhere;

    & > p {
      flex: 1 1 240px;
      min-width: 0;
    }

    &.warn {
      background: var(--warn-soft);
      color: var(--warn);
    }
  }
}
</style>

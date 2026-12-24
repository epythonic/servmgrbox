<!--
  Таблица служб. Щелчок по строке выбирает службу, двойной открывает сведения.
  Описание уходит из узкой таблицы: оно есть в сведениях.
-->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { ServiceUnit } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";

defineProps<{
  units: readonly ServiceUnit[];
  selected: string | null;
  hasMore: boolean;
}>();
const emit = defineEmits<{ select: [name: string]; details: [name: string]; more: [] }>();
const { t } = useI18n();

/** Автозапуск словами; незнакомое состояние — как его назвал systemd. */
function autostartText(unit: ServiceUnit): string {
  if (unit.autostart === null) return t("services.noData");
  return unit.autostart === "other" ? unit.autostartRaw ?? t("services.noData") : t(`services.autostart.${unit.autostart}`);
}
</script>

<template>
  <div class="scroll">
    <table class="services" data-services="table">
      <thead>
        <tr>
          <th scope="col">{{ t("services.columns.name") }}</th>
          <th scope="col">{{ t("services.columns.state") }}</th>
          <th scope="col" class="description">{{ t("services.columns.description") }}</th>
          <th scope="col">{{ t("services.columns.autostart") }}</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="unit in units" :key="unit.name" :class="{ selected: unit.name === selected }" :data-services-unit="unit.name" @click="emit('select', unit.name)" @dblclick="emit('details', unit.name)">
          <th scope="row" class="name">
            <!-- Щелчок обрабатывает строка: кнопка нужна клавиатуре и экранному диктору. -->
            <button type="button" class="pick" :title="unit.name" :aria-pressed="unit.name === selected" data-services="name">
              <span class="text">{{ unit.name }}</span>
              <span v-if="unit.guardsAccess" class="access" :title="t('services.access')" role="img" :aria-label="t('services.access')" data-services="access"><AppIcon name="key" :size="14" /></span>
            </button>
          </th>
          <td data-services="state">
            <span :class="['state', unit.active]"><span class="dot" aria-hidden="true" />{{ t(`services.active.${unit.active}`) }}</span>
            <span v-if="unit.sub !== t(`services.active.${unit.active}`)" class="sub">{{ unit.sub }}</span>
          </td>
          <td class="description" :title="unit.description ?? undefined" data-services="description">{{ unit.description ?? t("services.noData") }}</td>
          <td class="muted" data-services="autostart">{{ autostartText(unit) }}</td>
        </tr>
      </tbody>
    </table>
    <div v-if="hasMore" class="more">
      <AppButton data-services="more" @click="emit('more')">{{ t("services.list.more") }}</AppButton>
    </div>
  </div>
</template>

<style scoped>
@layer components {
  .scroll {
    min-height: 0;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
    container: services-table / inline-size;
  }

  .services {
    width: 100%;
    min-width: 480px;
    border-spacing: 0;
    border-collapse: separate;
  }

  th,
  td {
    height: 36px;
    padding: 0 12px;
    border-bottom: 1px solid var(--line);
    font-weight: 400;
    text-align: start;
    white-space: nowrap;
  }

  thead th {
    position: sticky;
    top: 0;
    z-index: 1;
    height: 34px;
    background: var(--panel);
    color: var(--muted);
    font-size: 13px;
  }

  tbody tr {
    cursor: default;

    &:last-child :is(th, td) {
      border-bottom: 0;
    }

    &:hover :is(th, td) {
      background: var(--hover);
    }

    &.selected :is(th, td) {
      background: var(--sel);
    }
  }

  .name {
    width: 40%;
    max-width: 0;
  }

  .pick {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 30px;
    border-radius: 6px;
  }

  .text {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .access {
    display: inline-flex;
    flex: none;
    color: var(--warn);
  }

  .state {
    display: inline-flex;
    align-items: center;
    gap: 8px;

    &.active {
      color: var(--acc);
    }

    &.failed {
      color: var(--err);
      font-weight: 600;
    }

    &:is(.inactive, .other) {
      color: var(--muted);
    }

    &:is(.activating, .deactivating, .reloading) {
      color: var(--warn);
    }
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: currentColor;
  }

  .sub {
    margin-inline-start: 8px;
    color: var(--muted);
    font-family: var(--mono);
    font-size: 13px;
  }

  .description {
    width: 60%;
    max-width: 0;
    overflow: hidden;
    color: var(--muted);
    text-overflow: ellipsis;
  }

  .muted {
    color: var(--muted);
  }

  .more {
    display: flex;
    justify-content: center;
    padding: 10px;
    border-top: 1px solid var(--line);
  }

  @container services-table (width < 760px) {
    .description {
      display: none;
    }

    .name {
      width: 100%;
    }
  }
}
</style>

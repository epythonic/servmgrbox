<!--
  Выбор групп отметками: имя не нужно набирать, и ошибиться в нём нельзя.
  Группы, которые дают полную власть над сервером, отмечены.
-->
<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountGroup } from "@/shared/api/models";
import { matchesQuery } from "@/shared/lib/keyboard-layout";
import SearchField from "@/shared/ui/SearchField.vue";
import { powerOf } from "./accounts";

const { groups, disabled } = defineProps<{ groups: readonly AccountGroup[]; disabled: boolean }>();
const chosen = defineModel<string[]>({ required: true });
const { t } = useI18n();
const query = ref("");
const visible = computed(() => groups.filter((group) => matchesQuery(group.name, query.value)));
const power = computed(() => powerOf(chosen.value));
</script>

<template>
  <fieldset class="picker" :disabled="disabled">
    <legend>{{ t("accounts.form.groups") }}</legend>
    <div class="search"><SearchField v-model="query" :label="t('accounts.form.findGroup')" data-users="group-search" /></div>
    <div class="options" data-users="group-options">
      <p v-if="!visible.length" class="muted">{{ t("accounts.form.noGroups") }}</p>
      <label v-for="group in visible" :key="group.name" class="option">
        <input v-model="chosen" type="checkbox" :value="group.name" :data-users-group="group.name" />
        <span class="name">{{ group.name }}</span>
        <span v-if="powerOf([group.name]).length" class="badge">{{ t("accounts.badge.power") }}</span>
      </label>
    </div>
    <p class="power" role="status" data-users="power">{{ power.length ? t("accounts.form.power", { names: power.join(", ") }) : "" }}</p>
  </fieldset>
</template>

<style scoped>
@layer components {
  .picker {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;

    & legend {
      margin-block-end: 6px;
      padding: 0;
    }
  }

  .search {
    display: flex;
  }

  .options {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    align-content: start;
    gap: 2px 12px;
    height: 132px;
    padding: 6px 10px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 6px;
  }

  .option {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    min-height: 26px;
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .badge {
    flex: none;
    padding: 1px 6px;
    border-radius: 10px;
    background: var(--warn-soft);
    color: var(--warn);
    font-size: 12px;
  }

  .muted {
    color: var(--muted);
  }

  .power {
    min-height: 1.5em;
    color: var(--warn);
  }
}
</style>

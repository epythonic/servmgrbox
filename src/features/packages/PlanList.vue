<!-- Часть плана: пакеты одного вида с версиями. Чужие для просьбы выделены. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { PlannedPackage } from "@/shared/api/models";
import { isReinstalled, type PlanPart } from "./packages";

const { marked = [] } = defineProps<{
  /** Вид изменений в пометке `data-packages-plan`, по которой его находят проверки. */
  kind: PlanPart;
  title: string;
  packages: readonly PlannedPackage[];
  /** Имена, которые пользователь не называл. */
  marked?: readonly string[];
}>();
const { t } = useI18n();

/** Версии пакета: «1.0 → 2.0» или одна. */
function versions(item: PlannedPackage): string {
  return [item.from, isReinstalled(item) ? null : item.to].filter(Boolean).join(" → ");
}
</script>

<template>
  <section :class="['part', kind]" :data-packages-plan="kind">
    <h3>{{ title }}</h3>
    <ul>
      <li v-for="item in packages" :key="item.name" :class="{ marked: marked.includes(item.name) }" :data-packages-planned="item.name">
        <span class="name">{{ item.name }}</span>
        <span class="versions">{{ versions(item) }}</span>
        <span v-if="item.security" class="security">{{ t("packages.badge.security") }}</span>
      </li>
    </ul>
  </section>
</template>

<style scoped>
@layer components {
  .part {
    display: flex;
    flex: none;
    flex-direction: column;
    gap: 4px;

    &.removals h3 {
      color: var(--err);
    }
  }

  h3 {
    font-size: 14px;
    font-weight: 600;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    flex-wrap: wrap;
    gap: 0 8px;
    padding: 2px 0;
    overflow-wrap: anywhere;

    &.marked .name {
      color: var(--err);
      font-weight: 600;
    }
  }

  .versions {
    color: var(--muted);
  }

  .security {
    color: var(--warn);
    font-size: 12px;
  }
}
</style>

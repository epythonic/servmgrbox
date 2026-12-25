<!--
  Вопрос об изменении пакетов: что сервер поставит, обновит и удалит. Согласие
  относится к этому плану. Если вместе с названным уйдёт что-то ещё или под
  угрозой доступ к серверу, главная кнопка — отказ. Закрытие окна ничего не
  меняет.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import type { PackageChange, PackagePlan } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { changeName, isEmpty, isRisky, listNames, unasked } from "./packages";
import PlanList from "./PlanList.vue";

const { change, plan } = defineProps<{
  change: PackageChange;
  plan: PackagePlan;
  /** Прежний план устарел, пока пользователь решал. */
  changed: boolean;
}>();
const emit = defineEmits<{ accept: []; close: [] }>();
const { t } = useI18n();
const format = useFormatters();

const title = computed(() => t(`packages.plan.title.${change.kind}`, { name: changeName(change) }));
const others = computed(() => unasked(change, plan).map(({ name }) => name));
const risky = computed(() => isRisky(change, plan));
const nothing = computed(() => isEmpty(change, plan));
/** Части плана в порядке важности; пустых нет. */
const parts = computed(() => (["removals", "installs", "upgrades"] as const).flatMap((kind) => {
  const { length } = plan[kind];
  return length ? [{ kind, title: t(`packages.plan.${kind}`, { count: format.number(length) }, length), packages: plan[kind] }] : [];
}));
/** Что ещё стоит знать до согласия. */
const notes = computed(() => [
  ...(change.kind === "finish" ? [t("packages.plan.finishText")] : []),
  ...(plan.approximate ? [t("packages.plan.approximate")] : []),
  ...(plan.downloadBytes ? [t("packages.plan.download", { size: format.bytes(plan.downloadBytes) })] : []),
  ...(plan.upgrades.length ? [t("packages.plan.settings")] : []),
  ...(plan.removals.length ? [t("packages.plan.removeSettings")] : []),
  ...(nothing.value ? [] : [t("packages.plan.noStop")]),
]);

let release: (() => void) | undefined;
onMounted(() => { release = holdNavigation(); });
onBeforeUnmount(() => release?.());
</script>

<template>
  <ModalDialog :label="title" data-packages="plan" @close="emit('close')">
    <div class="question">
      <h2>{{ title }}</h2>
      <div class="plan">
        <p v-if="changed" class="warn" role="status" data-packages="plan-changed">{{ t("packages.plan.changed") }}</p>
        <p v-if="plan.accessUnknown" class="warn" role="alert" data-packages="access-unknown">{{ t("packages.plan.accessUnknown") }}</p>
        <p v-if="others.length" class="warn" role="alert" data-packages="others">{{ t("packages.plan.others") }}</p>
        <p v-if="nothing" data-packages="nothing">{{ t("packages.plan.nothing") }}</p>
        <PlanList v-for="part in parts" :key="part.kind" :kind="part.kind" :title="part.title" :packages="part.packages" :marked="part.kind === 'removals' ? others : []" />
        <section v-if="plan.staying.length" class="staying" data-packages="staying">
          <h3>{{ t("packages.plan.staying", { count: format.number(plan.staying.length) }, plan.staying.length) }}</h3>
          <p>{{ listNames(plan.staying.map((item) => (item.held ? `${item.name} (${t("packages.badge.held")})` : item.name))) }}</p>
          <p class="muted">{{ t("packages.plan.stayingNote") }}</p>
        </section>
        <p v-for="note in notes" :key="note" class="muted" data-packages="plan-note">{{ note }}</p>
      </div>
      <div class="actions">
        <AppButton :variant="risky || nothing ? 'primary' : 'plain'" data-packages="decline" @click="emit('close')">{{ t("packages.plan.cancel") }}</AppButton>
        <AppButton v-if="!nothing" :variant="risky ? 'plain' : 'primary'" :class="{ danger: risky }" data-packages="accept" @click="emit('accept')">{{ t(`packages.plan.submit.${change.kind}`) }}</AppButton>
      </div>
    </div>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .question {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-height: 0;
    padding: 20px;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  h3 {
    font-size: 14px;
    font-weight: 600;
  }

  /* Прокручивается план: заголовок и кнопки видны всегда. */
  .plan {
    display: flex;
    flex: 0 1 auto;
    flex-direction: column;
    gap: 12px;
    min-height: 0;
    margin-inline: -4px;
    padding-inline: 4px;
    overflow: auto;
    overflow-wrap: anywhere;
  }

  .staying {
    display: flex;
    flex: none;
    flex-direction: column;
    gap: 4px;
  }

  .warn {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
  }

  .muted {
    color: var(--muted);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .danger {
    border-color: var(--err);
    color: var(--err);
  }
}
</style>

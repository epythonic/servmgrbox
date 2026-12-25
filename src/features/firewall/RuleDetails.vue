<!--
  Выбранное правило: запись файрвола целиком, что о нём стоит знать, и
  удаление, если приложение за него берётся.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { FirewallRule } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import { explanations, targetText } from "./rules";

const { rule } = defineProps<{
  rule: FirewallRule;
  /** Изменение файрвола ещё не кончилось. */
  acting: boolean;
}>();
const emit = defineEmits<{ remove: []; clear: [] }>();
const { t } = useI18n();
const name = computed(() => targetText(rule));

/** Сведения, у которых есть значение. */
const facts = computed(() => {
  const all = [
    { id: "written", value: rule.id },
    { id: "comment", value: rule.comment },
    { id: "interface", value: rule.interface },
    { id: "destination", value: rule.destination },
  ] as const;
  return all.filter((fact) => fact.value);
});
</script>

<template>
  <div class="selection" data-firewall="selection">
    <div class="line" role="toolbar" :aria-label="t('firewall.details.selected', { name })">
      <strong class="name" :title="name" data-firewall="selected">{{ name }}</strong>
      <AppButton v-if="rule.removable" icon="trash" :disabled="acting" :title="t('firewall.details.remove')" :aria-label="t('firewall.details.remove')" data-firewall="remove" @click="emit('remove')"><span class="label">{{ t("firewall.details.remove") }}</span></AppButton>
      <AppButton variant="quiet" icon="close" :label="t('firewall.details.clear')" data-firewall="clear" @click="emit('clear')" />
    </div>
    <p v-for="note in explanations(rule)" :key="note" class="note" data-firewall="note">{{ note }}</p>
    <dl class="facts" data-firewall="facts">
      <template v-for="fact in facts" :key="fact.id">
        <dt>{{ t(`firewall.details.${fact.id}`) }}</dt>
        <dd><code>{{ fact.value }}</code></dd>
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
    max-height: 40vh;
    padding: 8px 12px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--sel);
  }

  .line {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .name {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .note {
    overflow-wrap: anywhere;
  }

  .facts {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 4px 12px;

    & dt {
      color: var(--muted);
    }

    & dd {
      overflow-wrap: anywhere;
      user-select: text;
    }

    & code {
      font-family: var(--mono);
      font-size: 13px;
    }
  }

  /* Уже этого подпись кнопки не оставляет места имени. */
  @container firewall-under (width < 480px) {
    .label {
      display: none;
    }
  }
}
</style>

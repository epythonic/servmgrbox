<!-- Полоса выбранной записи: имя, кнопки действий, что о ней стоит знать и сведения. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import AppButton from "@/shared/ui/AppButton.vue";

defineProps<{
  name: string;
  notes: readonly string[];
  facts: readonly { id: string; label: string; value: string }[];
}>();
const emit = defineEmits<{ clear: [] }>();
const { t } = useI18n();
</script>

<template>
  <div class="selection" data-users="selection">
    <div class="line" role="toolbar" :aria-label="t('accounts.details.selected', { name })">
      <strong class="name" :title="name" data-users="selected">{{ name }}</strong>
      <slot />
      <AppButton variant="quiet" icon="close" :label="t('accounts.details.clear')" data-users="clear" @click="emit('clear')" />
    </div>
    <p v-for="note in notes" :key="note" class="note" data-users="note">{{ note }}</p>
    <dl class="facts" data-users="facts">
      <template v-for="fact in facts" :key="fact.id">
        <dt>{{ fact.label }}</dt>
        <dd :data-users-fact="fact.id">{{ fact.value }}</dd>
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
  }
}
</style>

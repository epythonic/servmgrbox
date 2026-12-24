<!--
  Выбранный ключ: отпечаток целиком, почему он не пустит, ограничения словами и
  параметры, как они записаны, и удаление.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AuthorizedKey } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import { explanations, keyName, limitLines } from "./keys";

const { item } = defineProps<{
  item: AuthorizedKey;
  /** Удаление этого ключа ещё не кончилось. */
  acting: boolean;
}>();
const emit = defineEmits<{ remove: []; clear: [] }>();
const { t } = useI18n();
const name = computed(() => keyName(item));
</script>

<template>
  <div class="selection" data-keys="selection">
    <div class="line" role="toolbar" :aria-label="t('keys.actions.selected', { name })" data-keys="actions">
      <strong class="name" :title="name" data-keys="selected">{{ name }}</strong>
      <AppButton icon="trash" :disabled="acting" :title="t('keys.actions.remove')" :aria-label="t('keys.actions.remove')" data-keys="remove" @click="emit('remove')"><span class="label">{{ t("keys.actions.remove") }}</span></AppButton>
      <AppButton variant="quiet" icon="close" :label="t('keys.actions.clear')" data-keys="clear" @click="emit('clear')" />
    </div>
    <p v-for="note in explanations(item)" :key="note" class="note" data-keys="note">{{ note }}</p>
    <dl class="facts" data-keys="facts">
      <dt>{{ t("keys.limits.fingerprint") }}</dt>
      <dd><code>{{ item.fingerprint }}</code></dd>
      <template v-for="limit in limitLines(item)" :key="limit.id">
        <dt>{{ limit.label }}</dt>
        <dd><code v-if="limit.id === 'command'">{{ limit.value }}</code><template v-else>{{ limit.value }}</template></dd>
      </template>
      <template v-if="item.options">
        <dt>{{ t("keys.limits.options") }}</dt>
        <dd><code data-keys="options">{{ item.options }}</code></dd>
      </template>
    </dl>
    <p v-if="item.limits.restricted" class="muted">{{ t("keys.limits.restricted") }}</p>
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

  .muted {
    color: var(--muted);
  }

  /* Уже этого подпись кнопки не оставляет места имени. */
  @container keys-under (width < 480px) {
    .label {
      display: none;
    }
  }
}
</style>

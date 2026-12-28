<!--
  Чем входить дальше: ключи компьютера, ключи агента и создание нового. Ключ,
  которым перейти нельзя, остаётся в списке с причиной: иначе его искали бы. То, что
  нужно для выбранного, стоит сразу под ним: в конце длинного списка его не видно.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { newKey, type KeyOption } from "./key-options";

const { options, disabled } = defineProps<{
  options: readonly KeyOption[];
  /** Агент ещё не ответил, какие у него ключи. */
  asking: boolean;
  disabled: boolean;
}>();
const chosen = defineModel<string>({ required: true });
const { t } = useI18n();

const groups = computed(() => (["file", "agent"] as const)
  .map((kind) => ({ kind, items: options.filter((option) => option.kind === kind) }))
  .filter(({ items }) => items.length));

/** Вид ключа и то, что о нём нужно знать до выбора. */
function noteOf(option: KeyOption): string {
  const state = option.kind === "file" ? option.file.state : null;
  const about = state && state !== "ready" ? [t(`keys.switch.state.${state}`)] : [];
  const usage = option.kind === "agent" && option.key.usage !== "usable" ? [t(`servers.agent.${option.key.usage}`)] : [];
  return [option.algorithm, ...about, ...usage].filter(Boolean).join(" · ");
}
</script>

<template>
  <div class="choice" role="radiogroup" :aria-label="t('keys.switch.choose')">
    <div v-for="group in groups" :key="group.kind" class="group">
      <h3>{{ t(`keys.switch.from.${group.kind}`) }}</h3>
      <template v-for="option in group.items" :key="option.id">
        <label :class="['option', { unusable: !option.usable }]" :data-switch-key="option.name">
          <input v-model="chosen" type="radio" name="login-key" :value="option.id" :disabled="disabled || !option.usable" />
          <span class="words">
            <strong>{{ option.name || t("servers.agent.unnamed") }}</strong>
            <span class="note">{{ noteOf(option) }}</span>
            <code v-if="chosen === option.id && option.fingerprint">{{ option.fingerprint }}</code>
          </span>
        </label>
        <slot v-if="chosen === option.id" />
      </template>
    </div>
    <p v-if="asking" class="note" role="status">{{ t("servers.agent.asking") }}</p>
    <label class="option" data-switch-key="new">
      <input v-model="chosen" type="radio" name="login-key" :value="newKey" :disabled="disabled" />
      <span class="words">
        <strong>{{ t("keys.switch.new") }}</strong>
        <span class="note">{{ t("keys.switch.newNote") }}</span>
      </span>
    </label>
    <slot v-if="chosen === newKey" />
  </div>
</template>

<style scoped>
@layer components {
  .choice,
  .group {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .choice {
    gap: 14px;
  }

  h3 {
    font-size: 13px;
    font-weight: 600;
  }

  .option {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 8px 12px;
    border: 1px solid var(--line);
    border-radius: 6px;

    &:has(input:checked) {
      border-color: var(--acc);
      background: var(--sel);
    }

    & input {
      flex: none;
      margin-top: 3px;
      accent-color: var(--acc);
    }
  }

  .unusable strong {
    color: var(--muted);
  }

  .words {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    overflow-wrap: anywhere;

    & strong {
      font-weight: 600;
    }

    & code {
      font: 12px var(--mono);
      user-select: text;
    }
  }

  .note {
    color: var(--muted);
    font-size: 13px;
  }
}
</style>

<!--
  Ключ, которым входит ssh-agent: список того, что у агента есть, и адрес самого
  агента. Если агент не отвечает, выбранное раньше остаётся: сохранить сервер
  это не мешает.
-->
<script setup lang="ts">
import { computed, ref, shallowRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { AgentKeyChoice, AgentKeys } from "@/shared/api/models";
import { listAgentKeys } from "@/shared/api/servers";
import { errorText } from "@/shared/lib/error-text";
import AppButton from "@/shared/ui/AppButton.vue";
import TextField from "@/shared/ui/TextField.vue";
import ChoiceField from "@/shared/ui/ChoiceField.vue";

const { error = "" } = defineProps<{ error?: string }>();
/** Открытый ключ строкой; пусто, если не выбран. */
const chosen = defineModel<string>("chosen", { required: true });
/** Адрес агента; пусто — системный. */
const address = defineModel<string>("address", { required: true });
const { t } = useI18n();
const found = shallowRef<AgentKeys | null>(null);
const asking = ref(true);
/** Номер последнего вопроса: ответ на прежний адрес уже не нужен. */
let asked = 0;

/** Вид и данные ключа без имени: имя у того же ключа агент может сменить. */
function dataOf(publicKey: string): string {
  return publicKey.split(" ", 2).join(" ");
}

const keys = computed(() => found.value?.keys ?? []);
const listed = computed(() => keys.value.find(({ publicKey }) => dataOf(publicKey) === dataOf(chosen.value)) ?? null);
/** Выбранный ключ, которого в списке нет. */
const absent = computed(() => (chosen.value && !listed.value ? found.value?.known ?? null : null));
const shown = computed(() => listed.value ?? absent.value);
const value = computed({
  get: () => dataOf(chosen.value),
  set: (data: string) => { chosen.value = keys.value.find(({ publicKey }) => dataOf(publicKey) === data)?.publicKey ?? (data ? chosen.value : ""); },
});
const usable = computed(() => keys.value.some(({ usage }) => usage === "usable"));
/** Почему выбирать не из чего. */
const problem = computed(() => {
  if (!found.value || asking.value) return "";
  if (found.value.state !== "listed") return t(`servers.agent.${found.value.state}`);
  return keys.value.length ? "" : t("servers.agent.empty");
});

/** Спрашивает агента о ключах. Подтверждения для этого не нужно. */
async function ask(): Promise<void> {
  const number = ++asked;
  asking.value = true;
  let answer: AgentKeys;
  try {
    answer = await listAgentKeys(address.value.trim(), chosen.value);
  } catch (failure) {
    answer = { state: "unavailable", address: null, detail: errorText(failure), keys: [], known: null };
  }
  if (number !== asked) return;
  found.value = answer;
  asking.value = false;
}

// Адрес набирают по буквам: спрашивать о каждой незачем.
watch(address, (_now, before, onCleanup) => {
  const timer = setTimeout(() => void ask(), before === undefined ? 0 : 400);
  onCleanup(() => clearTimeout(timer));
}, { immediate: true });

/** Ключ в списке: имя и вид, а у негодного — почему его не выбрать. */
function describe({ name, algorithm, usage }: AgentKeyChoice): string {
  const words = [name || t("servers.agent.unnamed"), algorithm];
  return (usage === "usable" ? words : [...words, t(`servers.agent.${usage}`)]).filter(Boolean).join(" · ");
}
</script>

<template>
  <div class="agent-key">
    <div class="line">
      <ChoiceField v-model="value" :label="t('servers.agent.key')" :error="error" data-server-field="agentKey">
        <option value="">{{ t(usable || !found ? "servers.agent.choose" : "servers.agent.none") }}</option>
        <option v-if="absent" :value="dataOf(chosen)">{{ describe(absent) }}</option>
        <option v-for="key in keys" :key="key.publicKey" :value="dataOf(key.publicKey)" :disabled="key.usage !== 'usable'">{{ describe(key) }}</option>
      </ChoiceField>
      <AppButton icon="refresh" :disabled="asking" data-server-form="agent-refresh" @click="ask">{{ t("servers.agent.refresh") }}</AppButton>
    </div>
    <div class="state" role="status" data-server-form="agent-state">
      <!-- Длинное имя не оставляет в списке места виду ключа. -->
      <p v-if="shown"><code>{{ shown.algorithm }} {{ shown.fingerprint }}</code></p>
      <p v-if="asking">{{ t("servers.agent.asking") }}</p>
      <p v-else-if="absent && found?.state === 'listed'" class="warning">{{ t("servers.agent.absent") }}</p>
      <p v-if="problem" class="bad">{{ problem }}</p>
      <p v-if="problem && found?.detail"><code>{{ found.detail }}</code></p>
    </div>
    <TextField v-model="address" class="mono" :label="t('servers.agent.address')" :hint="t('servers.agent.addressHint')" data-server-field="agentPath" />
    <p>{{ t("servers.agent.about") }}</p>
  </div>
</template>

<style scoped>
@layer components {
  .agent-key {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: 8px;

    & > .choice-field {
      flex: 1 1 260px;
    }
  }

  .state {
    display: flex;
    flex-direction: column;
    gap: 4px;
    overflow-wrap: anywhere;

    &:not(:has(*)) {
      display: none;
    }
  }

  p {
    color: var(--muted);

    &.bad {
      color: var(--err);
    }

    &.warning {
      color: var(--text);
    }
  }

  code {
    font: 12px var(--mono);
    user-select: text;
  }
}
</style>

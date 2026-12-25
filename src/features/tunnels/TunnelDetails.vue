<!-- Выбранный туннель: что он делает, можно ли им пользоваться, что ему мешает и что с ним можно сделать. -->
<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { TunnelConfig, TunnelState } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { tunnelFailureText } from "@/shared/lib/tunnel-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import { copyAddress } from "./actions";
import { addressToUse, bindOf, isActive, isLoopback, refusalText, targetOf } from "./tunnels";

const { tunnel, state, busy } = defineProps<{
  tunnel: TunnelConfig;
  state: TunnelState;
  /** Туннель сейчас останавливается или удаляется. */
  busy: boolean;
}>();
const emit = defineEmits<{ start: []; stop: []; edit: []; remove: []; clear: [] }>();
const { t } = useI18n();
const format = useFormatters();

const active = computed(() => isActive(state));
const address = computed(() => addressToUse(tunnel));
const failure = computed(() => ("failure" in state ? tunnelFailureText(state.failure) : null));
const refusal = computed(() => (state.status === "running" ? state.lastRefusal : null));
/** Что сказать о самом состоянии: с какого времени, когда следующая попытка. */
const since = computed(() => {
  if (state.status === "running") return t("tunnels.details.since", { time: format.time(state.since) });
  return state.status === "reconnecting" ? t("tunnels.details.retry", { time: format.time(state.retryAt) }) : "";
});
/** Где туннель слушает на самом деле, если об этом есть что сказать. */
const place = computed(() => {
  if (state.status !== "running" || tunnel.kind !== "remote") return null;
  if (!state.listens) return { text: t("tunnels.details.placeUnknown"), warning: false };
  const addresses = state.listens.join(", ");
  if (state.narrowed) return { text: t("tunnels.details.narrowed", { addresses }), warning: true };
  return { text: addresses, warning: false };
});
/** Кто, кроме этого компьютера или сервера, может подключиться. */
const open = computed(() => tunnel.kind !== "socks" && !isLoopback(tunnel.bindHost) && !(state.status === "running" && state.narrowed));

const copied = ref(false);
watch(() => tunnel.id, () => { copied.value = false; });
/** Кладёт адрес для программы в буфер обмена. */
async function copy(): Promise<void> {
  const { id, serverId } = tunnel;
  if (!address.value || !await copyAddress(serverId, address.value)) return;
  copied.value = tunnel.id === id;
}
</script>

<template>
  <div class="selection" data-tunnels="selection">
    <div class="line" role="toolbar" :aria-label="t('tunnels.details.selected', { name: tunnel.name })">
      <strong class="name" data-tunnels="selected">{{ tunnel.name }}</strong>
      <AppButton v-if="active" icon="stop" :disabled="busy" data-tunnels="stop" @click="emit('stop')">{{ t("tunnels.details.stop") }}</AppButton>
      <AppButton v-if="!active" icon="play" :disabled="busy" data-tunnels="start" @click="emit('start')">{{ t("tunnels.details.start") }}</AppButton>
      <AppButton icon="edit" :disabled="busy" data-tunnels="edit" @click="emit('edit')">{{ t("tunnels.details.edit") }}</AppButton>
      <AppButton icon="trash" :disabled="busy" data-tunnels="remove" @click="emit('remove')">{{ t("tunnels.details.remove") }}</AppButton>
      <AppButton variant="quiet" icon="close" :label="t('tunnels.details.clear')" data-tunnels="clear" @click="emit('clear')" />
    </div>
    <p class="muted" data-tunnels="purpose">{{ t(`tunnels.kinds.${tunnel.kind}.name`) }}: {{ t(`tunnels.kinds.${tunnel.kind}.hint`) }}</p>

    <dl class="facts" data-tunnels="facts">
      <dt>{{ t("tunnels.columns.state") }}</dt>
      <dd data-tunnels-fact="state">
        {{ t(`tunnels.states.${state.status}`) }}<template v-if="since">, {{ since }}</template>
        <template v-if="failure">
          <p class="bad" data-tunnels="failure">{{ failure.title }}</p>
          <p v-if="failure.detail" class="muted">{{ t("operations.serverMessage") }}: {{ failure.detail }}</p>
        </template>
      </dd>
      <dt>{{ t(tunnel.kind === "remote" ? "tunnels.details.bindRemote" : "tunnels.details.bindLocal") }}</dt>
      <dd data-tunnels-fact="bind">
        <code>{{ bindOf(tunnel) }}</code>
        <p v-if="open" class="warn" data-tunnels="open">{{ t(tunnel.kind === "remote" ? "tunnels.details.openRemote" : "tunnels.details.openLocal") }}</p>
      </dd>
      <template v-if="place">
        <dt>{{ t("tunnels.details.place") }}</dt>
        <dd :class="{ warn: place.warning }" data-tunnels-fact="place">{{ place.text }}</dd>
      </template>
      <dt>{{ t(tunnel.kind === "remote" ? "tunnels.details.targetRemote" : "tunnels.details.targetLocal") }}</dt>
      <dd data-tunnels-fact="target"><code v-if="tunnel.kind !== 'socks'">{{ targetOf(tunnel) }}</code><template v-else>{{ targetOf(tunnel) }}</template></dd>
      <template v-if="address">
        <dt>{{ t("tunnels.details.use") }}</dt>
        <dd class="use" data-tunnels-fact="use"><code>{{ address }}</code> <AppButton icon="copy" data-tunnels="copy" @click="copy">{{ t(copied ? "tunnels.details.copied" : "tunnels.details.copy") }}</AppButton></dd>
      </template>
      <template v-if="state.status === 'running'">
        <dt>{{ t("tunnels.columns.connections") }}</dt>
        <dd data-tunnels-fact="connections">{{ format.number(state.connections) }}</dd>
      </template>
      <template v-if="refusal">
        <dt>{{ t("tunnels.details.lastRefusal") }}</dt>
        <dd class="warn" data-tunnels-fact="refusal">{{ format.time(refusal.at) }}: {{ refusalText(refusal) }}<template v-if="refusal.detail"> {{ refusal.detail }}</template></dd>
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
    gap: 8px;
    min-width: 0;
    padding: 8px 12px 12px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--sel);
    overflow-wrap: anywhere;
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .name {
    flex: 1 1 120px;
    min-width: 0;
    font-weight: 600;
  }

  .facts {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    align-items: baseline;
    gap: 6px 12px;
    margin: 0;

    & dt {
      color: var(--muted);
    }

    & dd {
      margin: 0;
      user-select: text;
    }
  }

  .use {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 12px;
  }

  code {
    font-family: var(--mono);
  }

  .muted {
    color: var(--muted);
  }

  .warn {
    color: var(--warn);
  }

  .bad {
    color: var(--err);
  }
}
</style>

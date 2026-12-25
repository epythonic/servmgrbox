<!--
  Форма туннеля. Поля проверяет бэкенд при сохранении и называет то, которое
  надо исправить; введённое при отказе остаётся. Правка работающего туннеля
  запускает его заново.
-->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, shallowRef, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile, TunnelConfig, TunnelField } from "@/shared/api/models";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { describeTunnelError, isTunnelFailure } from "@/shared/lib/tunnel-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction } from "@/shared/ui/confirm";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { save } from "./actions";
import { useTunnels } from "./store";
import TunnelAddress from "./TunnelAddress.vue";
import { inputOf, isActive, portNumber, samePort, tunnelKinds, type TunnelDraft } from "./tunnels";

const { server, draft, tunnels } = defineProps<{
  server: ServerProfile;
  /** Поля, с которыми форма открылась. */
  draft: TunnelDraft;
  /** Остальные туннели сервера: по ним видно, что порт уже занят. */
  tunnels: readonly TunnelConfig[];
}>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const store = useTunnels();

const fields = reactive({ ...draft });
const form = useTemplateRef("form");
/** Отказ, который относится к полю, и отказ, который не относится ни к одному. */
const refused = shallowRef<{ field: TunnelField; text: string } | null>(null);
const problem = shallowRef<readonly string[]>([]);
const saving = ref(false);
const dirty = computed(() => JSON.stringify(fields) !== JSON.stringify(draft));
const active = computed(() => draft.id !== null && isActive(store.tunnelState(draft.id)));
const neighbour = computed(() => samePort(tunnels, draft.id, fields.kind, portNumber(fields.bindPort)));

let release: (() => void) | undefined;
onMounted(() => {
  release = holdNavigation(() => dirty.value || saving.value);
  focus("name");
});
onBeforeUnmount(() => release?.());

/** Ставит курсор в поле. */
function focus(field: TunnelField): void {
  form.value?.querySelector<HTMLInputElement>(`[data-tunnels-field="${field}"]`)?.focus();
}

/** Ошибка поля; пусто, если её нет. */
function errorOf(field: TunnelField): string {
  return refused.value?.field === field ? refused.value.text : "";
}

/** Поле изменили: прежний отказ к нему уже не относится. */
function touched(field: TunnelField): void {
  if (refused.value?.field === field) refused.value = null;
}

/** Закрывает форму; введённое без спроса не пропадает. */
async function close(): Promise<void> {
  if (saving.value) return;
  const agreed = !dirty.value || await confirmAction({ title: t("tunnels.confirm.closeTitle"), text: [t("tunnels.confirm.closeText")], confirmLabel: t("tunnels.confirm.close"), cancelLabel: t("tunnels.confirm.stay") });
  if (agreed) emit("close");
}

/** Сохраняет туннель; отказ возвращает к полю, которое надо исправить. */
async function submit(andStart: boolean): Promise<void> {
  if (saving.value) return;
  saving.value = true;
  refused.value = null;
  problem.value = [];
  let saved = false;
  try {
    saved = await save(inputOf(server.id, fields), andStart);
  } catch (error) {
    if (isTunnelFailure(error) && error.field) refused.value = { field: error.field, text: describeTunnelError(error).title };
    else if (!(error instanceof OperationCancelledError)) {
      const { title, detail } = describeTunnelError(error);
      problem.value = detail ? [title, detail] : [title];
    }
  }
  saving.value = false;
  if (saved) return emit("close");
  await nextTick();
  if (refused.value) focus(refused.value.field);
}
</script>

<template>
  <ModalDialog :label="t(draft.id ? 'tunnels.form.editTitle' : 'tunnels.form.newTitle')" data-tunnels="form" @close="close">
    <form ref="form" class="form" @submit.prevent="submit(true)">
      <h2>{{ t(draft.id ? "tunnels.form.editTitle" : "tunnels.form.newTitle") }}</h2>

      <fieldset :disabled="saving">
        <legend>{{ t("tunnels.form.kind") }}</legend>
        <label v-for="kind in tunnelKinds" :key="kind" class="choice">
          <input v-model="fields.kind" type="radio" name="tunnel-kind" :value="kind" :data-tunnels-kind="kind" />
          <span><strong>{{ t(`tunnels.kinds.${kind}.name`) }}</strong><small>{{ t(`tunnels.kinds.${kind}.hint`) }}</small></span>
        </label>
      </fieldset>

      <div class="field">
        <label for="tunnel-name">{{ t("tunnels.form.name") }}</label>
        <input id="tunnel-name" v-model="fields.name" :readonly="saving" :aria-invalid="errorOf('name') !== ''" aria-describedby="tunnel-name-error" autocomplete="off" data-tunnels-field="name" @input="touched('name')" />
        <p id="tunnel-name-error" class="error" role="status" data-tunnels-error="name">{{ errorOf("name") }}</p>
      </div>

      <TunnelAddress v-model:host="fields.bindHost" v-model:port="fields.bindPort" side="bind" :title="t(fields.kind === 'remote' ? 'tunnels.form.bindRemote' : 'tunnels.form.bindLocal')" :readonly="saving" :host-error="errorOf('bindHost')" :port-error="errorOf('bindPort')" @touched="touched">
        <p v-if="neighbour" class="muted" role="status" data-tunnels="neighbour">{{ t("tunnels.form.samePort", { name: neighbour.name }) }}</p>
      </TunnelAddress>
      <TunnelAddress v-if="fields.kind !== 'socks'" v-model:host="fields.targetHost" v-model:port="fields.targetPort" side="target" :title="t(fields.kind === 'remote' ? 'tunnels.form.targetRemote' : 'tunnels.form.targetLocal')" :readonly="saving" :host-error="errorOf('targetHost')" :port-error="errorOf('targetPort')" @touched="touched" />

      <div v-if="problem.length" class="problem" role="alert" data-tunnels="problem"><p v-for="line in problem" :key="line">{{ line }}</p></div>

      <div class="actions">
        <AppButton :disabled="saving" data-tunnels="cancel" @click="close">{{ t("tunnels.form.cancel") }}</AppButton>
        <AppButton v-if="!active" :disabled="saving" data-tunnels="save" @click="submit(false)">{{ t("tunnels.form.save") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="saving" data-tunnels="save-start">{{ t(active ? "tunnels.form.saveRestart" : "tunnels.form.saveStart") }}</AppButton>
      </div>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .form {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px;
    overflow: auto;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
  }

  fieldset {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 0;
    border: 0;

    & legend {
      margin-block-end: 6px;
      padding: 0;
    }
  }

  .choice {
    display: flex;
    align-items: baseline;
    gap: 8px;

    & input {
      accent-color: var(--acc);
    }

    & span {
      display: flex;
      flex-direction: column;
      min-width: 0;
    }

    & strong {
      font-weight: 500;
    }

    & small {
      color: var(--muted);
      font-size: 13px;
    }
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;

    & input {
      width: 100%;
      min-height: 32px;
      padding: 6px 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);

      &[aria-invalid="true"] {
        border-color: var(--err);
      }
    }
  }

  .error {
    color: var(--err);

    &:empty {
      display: none;
    }
  }

  .muted {
    color: var(--muted);
  }

  .problem {
    padding: 8px 12px;
    border: 1px solid var(--err);
    border-radius: 6px;
    background: var(--err-soft);
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>

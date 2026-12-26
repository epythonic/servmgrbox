<!-- Адрес и порт одной стороны туннеля с ошибками под полями. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import type { TunnelField } from "@/shared/api/models";

const { side } = defineProps<{
  /** Какая это сторона: где принимать или куда вести. */
  side: "bind" | "target";
  title: string;
  readonly: boolean;
  /** Ошибки полей; пусто, если их нет. */
  hostError: string;
  portError: string;
}>();
const host = defineModel<string>("host", { required: true });
const port = defineModel<string>("port", { required: true });
const emit = defineEmits<{ touched: [field: TunnelField] }>();
const { t } = useI18n();
</script>

<template>
  <div class="address" role="group" :aria-labelledby="`tunnel-${side}`">
    <span :id="`tunnel-${side}`" class="title">{{ title }}</span>
    <div class="field">
      <label :for="`tunnel-${side}-host`">{{ t("tunnels.form.host") }}</label>
      <input :id="`tunnel-${side}-host`" v-model="host" :readonly="readonly" :aria-invalid="hostError !== ''" :aria-describedby="`tunnel-${side}-error`" autocomplete="off" autocapitalize="off" spellcheck="false" :data-tunnels-field="`${side}Host`" @input="emit('touched', `${side}Host`)" />
    </div>
    <div class="field">
      <label :for="`tunnel-${side}-port`">{{ t("tunnels.form.port") }}</label>
      <input :id="`tunnel-${side}-port`" v-model="port" inputmode="numeric" :readonly="readonly" :aria-invalid="portError !== ''" :aria-describedby="`tunnel-${side}-error`" autocomplete="off" :data-tunnels-field="`${side}Port`" @input="emit('touched', `${side}Port`)" />
    </div>
    <p :id="`tunnel-${side}-error`" class="error" role="status" :data-tunnels-error="side">{{ hostError || portError }}</p>
    <div class="note"><slot /></div>
  </div>
</template>

<style scoped>
@layer components {
  .address {
    display: grid;
    grid-template-columns: minmax(0, 3fr) minmax(0, 1fr);
    gap: 6px 14px;
  }

  .title,
  .error,
  .note {
    grid-column: 1 / -1;
  }

  .title {
    font-weight: 500;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;

    & label {
      color: var(--muted);
      font-size: 13px;
    }

    & input {
      width: 100%;
      min-height: 32px;
      padding: 6px 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
      font-family: var(--mono);

      &[aria-invalid="true"] {
        border-color: var(--err);
      }
    }
  }

  .error {
    color: var(--err);
  }

  .error,
  .note {
    &:empty {
      display: none;
    }
  }
}
</style>

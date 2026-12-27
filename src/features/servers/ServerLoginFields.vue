<!-- Чем входить на сервер: пароль, ключ с фразой или ключ у агента, и пароль sudo для действий от root. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AuthMethod, SavedSecrets, ServerField, SshKey } from "@/shared/api/models";
import AgentKeyField from "./AgentKeyField.vue";
import FormSection from "./FormSection.vue";
import KeyFileField from "./KeyFileField.vue";
import SecretField from "./SecretField.vue";
import type { ServerFields } from "./server-form";

const { errors, saved } = defineProps<{
  errors: Partial<Record<ServerField, string>>;
  /** Какие секреты сохранены; `null` — хранилище заперто, и это неизвестно. */
  saved: SavedSecrets | null;
  copied: boolean;
  keys: readonly SshKey[];
}>();
const fields = defineModel<ServerFields>("fields", { required: true });
const emit = defineEmits<{ touched: [field: ServerField] }>();
const { t } = useI18n();
const methods: readonly AuthMethod[] = ["password", "privateKey", "agent"];

/** Путь к ключу; правка убирает прежнюю причину отказа. */
const keyPath = computed({
  get: () => fields.value.keyPath,
  set: (path: string) => {
    fields.value.keyPath = path;
    emit("touched", "keyPath");
  },
});
/** Ключ у агента; выбор убирает прежнюю причину отказа. */
const agentKey = computed({
  get: () => fields.value.agentKey,
  set: (key: string) => {
    fields.value.agentKey = key;
    emit("touched", "agentKey");
  },
});
const phraseReady = computed(() => {
  const { mode, value } = fields.value.secrets.keyPassphrase;
  // Заперто — неизвестно, а просить то, что может быть сохранено, незачем.
  return value !== "" || (mode === "keep" && saved?.keyPassphrase !== false);
});
</script>

<template>
  <FormSection :title="t('servers.form.login')">
    <div class="methods" role="radiogroup" :aria-label="t('servers.form.login')">
      <label v-for="method in methods" :key="method">
        <input v-model="fields.authMethod" type="radio" name="auth-method" :value="method" :data-server-auth="method" />
        <span>{{ t(`servers.form.auth.${method}`) }}</span>
      </label>
    </div>
    <SecretField v-if="fields.authMethod === 'password'" v-model:entry="fields.secrets.password" field="password" :label="t('servers.form.password')" :saved="saved && saved.password" :copied="copied" :hint="t('servers.form.passwordHint')" />
    <AgentKeyField v-else-if="fields.authMethod === 'agent'" v-model:chosen="agentKey" v-model:address="fields.agentPath" :error="errors.agentKey" />
    <template v-else>
      <KeyFileField v-model="keyPath" :keys="keys" :error="errors.keyPath" :phrase-ready="phraseReady" />
      <SecretField v-model:entry="fields.secrets.keyPassphrase" field="keyPassphrase" :label="t('servers.form.passphrase')" :saved="saved && saved.keyPassphrase" :copied="copied" :hint="t('servers.form.passphraseHint')" />
    </template>
    <SecretField v-model:entry="fields.secrets.sudoPassword" field="sudoPassword" :label="t('servers.form.sudo')" :saved="saved && saved.sudoPassword" :copied="copied" :hint="t('servers.form.sudoHint')" />
  </FormSection>
</template>

<style scoped>
@layer components {
  .methods {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;

    & label {
      display: flex;
      align-items: center;
      gap: 8px;
      min-height: 32px;
      padding: 0 12px;
      border: 1px solid var(--line);
      border-radius: 6px;
      cursor: pointer;

      &:has(:checked) {
        border-color: var(--acc);
        background: var(--sel);
      }
    }

    & input {
      accent-color: var(--acc);
    }
  }
}
</style>

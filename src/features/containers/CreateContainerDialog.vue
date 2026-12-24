<!--
  Форма нового контейнера. Ошибка в поле названа до отправки, отказ сервера
  показан в окне, и введённое остаётся на месте. Образ может качаться долго,
  поэтому во время создания окно можно убрать: форма запоминается до удачи.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { createContainer } from "./actions";
import { draftOf, emptyForm, isTouched, problemOf, restartPolicies } from "./creation";
import { useContainers } from "./store";

const { serverId } = defineProps<{ serverId: string }>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const store = useContainers();

/** Форма, оставленная прошлым созданием, которое не удалось или ещё идёт. */
const form = reactive({ ...(store.stateOf(serverId).form ?? emptyForm()) });
const working = ref(false);
const problem = ref<readonly string[]>([]);
const image = useTemplateRef("image");
const canSubmit = computed(() => !working.value && form.image.trim() !== "");

/** Поля со списком значений, по одному в строке. */
const listFields = ["ports", "environment", "volumes"] as const;
/** Короткие поля рядом друг с другом. */
const shortFields = ["network", "memory", "cpus"] as const;

let release: (() => void) | undefined;
let alive = true;
onMounted(() => {
  release = holdNavigation(() => !working.value && isTouched(form));
  image.value?.focus();
});
onBeforeUnmount(() => { alive = false; release?.(); });

/**
 * Закрывает окно. Во время создания форма уже запомнена, и действие идёт
 * дальше; иначе пользователь от неё отказался, и она забывается.
 */
function close(): void {
  if (!working.value) store.keepForm(serverId, null);
  emit("close");
}

/** Проверяет поля и создаёт контейнер. */
async function submit(): Promise<void> {
  if (!canSubmit.value) return;
  const draft = draftOf(form);
  const wrong = problemOf(draft);
  if (wrong) {
    problem.value = [t(`containers.create.problem.${wrong.field}`, { value: wrong.value })];
    return;
  }
  working.value = true;
  problem.value = [];
  store.keepForm(serverId, { ...form });
  const refused = await createContainer(serverId, draft);
  if (!alive) return;
  working.value = false;
  if (!refused) {
    emit("close");
    return;
  }
  problem.value = refused;
  // То же самое уже сказано в окне: второй раз под ним это не нужно.
  if (refused.length) store.setNotice(serverId, "containers", null);
}
</script>

<template>
  <ModalDialog :label="t('containers.create.title')" data-containers="create-dialog" @close="close">
    <form class="form" @submit.prevent="submit">
      <h2>{{ t("containers.create.title") }}</h2>
      <!-- Прокручиваются поля, а кнопки и отказ всегда на виду. -->
      <div class="fields">
        <fieldset :disabled="working">
          <label class="field">
            <span>{{ t("containers.create.image") }}</span>
            <input ref="image" v-model="form.image" type="text" placeholder="nginx:latest" autocomplete="off" autocapitalize="off" spellcheck="false" data-containers-field="image" />
            <small>{{ t("containers.create.imageHint") }}</small>
          </label>
          <div class="pair">
            <label class="field">
              <span>{{ t("containers.create.name") }}</span>
              <input v-model="form.name" type="text" placeholder="web" autocomplete="off" autocapitalize="off" spellcheck="false" data-containers-field="name" />
            </label>
            <label class="field">
              <span>{{ t("containers.create.restart") }}</span>
              <span class="choice">
                <select v-model="form.restartPolicy" data-containers-field="restart">
                  <option v-for="policy in restartPolicies" :key="policy" :value="policy">{{ t(`containers.restart.${policy}`) }}</option>
                </select>
                <AppIcon name="chevron" />
              </span>
            </label>
          </div>
          <label class="field">
            <span>{{ t("containers.create.command") }}</span>
            <input v-model="form.command" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" data-containers-field="command" />
            <small>{{ t("containers.create.commandHint") }}</small>
          </label>
          <label v-for="field in listFields" :key="field" class="field">
            <span>{{ t(`containers.create.${field}`) }}</span>
            <textarea v-model="form[field]" rows="2" autocomplete="off" autocapitalize="off" spellcheck="false" :data-containers-field="field" />
            <small>{{ t(`containers.create.${field}Hint`) }}</small>
          </label>
          <div class="triple">
            <label v-for="field in shortFields" :key="field" class="field">
              <span>{{ t(`containers.create.${field}`) }}</span>
              <input v-model="form[field]" type="text" :placeholder="{ network: 'bridge', memory: '512m', cpus: '0.5' }[field]" autocomplete="off" autocapitalize="off" spellcheck="false" :data-containers-field="field" />
            </label>
          </div>
          <label class="check">
            <input v-model="form.removeOnExit" type="checkbox" data-containers-field="remove-on-exit" />
            <span>{{ t("containers.create.removeOnExit") }}</span>
          </label>
        </fieldset>
      </div>
      <div v-if="problem.length" class="problem" role="alert" data-containers="create-problem"><p v-for="line in problem" :key="line">{{ line }}</p></div>
      <div class="actions">
        <AppButton data-containers="create-cancel" @click="close">{{ t(working ? "containers.create.background" : "containers.create.cancel") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="!canSubmit" data-containers="create-submit">{{ t(working ? "containers.create.working" : "containers.create.submit") }}</AppButton>
      </div>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .form,
  fieldset {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  .form {
    max-height: calc(100vh - 34px);
    padding: 20px;
  }

  .fields {
    flex: 0 1 auto;
    min-height: 0;
    overflow-y: auto;
  }

  fieldset {
    margin: 0;
    padding: 2px;
    border: 0;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
  }

  .pair,
  .triple {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
    gap: 12px;
  }

  .field {
    display: flex;
    flex: none;
    flex-direction: column;
    gap: 4px;
    min-width: 0;

    & :is(input, select, textarea) {
      min-width: 0;
      min-height: 32px;
      padding: 0 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
      color: var(--text);
      font-family: var(--mono);
    }

    & textarea {
      padding-block: 6px;
      resize: vertical;
    }

    /* Системный список в WebKit ниже соседних полей и высоту не слушает. */
    & .choice {
      display: grid;
      align-items: center;

      & > * {
        grid-area: 1 / 1;
      }

      & select {
        padding-inline-end: 32px;
        appearance: none;
      }

      & svg {
        justify-self: end;
        margin-inline-end: 10px;
        color: var(--muted);
        rotate: 90deg;
        pointer-events: none;
      }
    }

    & small {
      color: var(--muted);
      font-size: 13px;
    }
  }

  .check {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .problem {
    display: flex;
    flex: none;
    flex-direction: column;
    gap: 4px;
    padding: 10px 12px;
    border-radius: 6px;
    background: var(--err-soft);
    color: var(--err);
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    flex: none;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>

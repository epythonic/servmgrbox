<!--
  Окно с одним полем: какой образ скачать или как назвать новый том или сеть.
  Скачивание идёт минутами, поэтому окно закрывается сразу, а итог остаётся на
  экране образов. Отказ создать том или сеть показан в окне, рядом с именем; если
  действие ждёт в очереди, окно можно убрать, и отказ останется на экране.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { createResource, pullImage, type PlainSection } from "./actions";
import { emptyForm, problemOf, draftOf } from "./creation";
import { useContainers } from "./store";

const { serverId, section } = defineProps<{ serverId: string; section: PlainSection }>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const store = useContainers();

const name = ref("");
const working = ref(false);
const problem = ref<readonly string[]>([]);
const field = useTemplateRef("field");
const title = computed(() => t({ images: "containers.actions.pull", volumes: "containers.actions.createVolume", networks: "containers.actions.createNetwork" }[section]));
const label = computed(() => t({ images: "containers.name.pull", volumes: "containers.name.volume", networks: "containers.name.network" }[section]));

let release: (() => void) | undefined;
let alive = true;
onMounted(() => {
  release = holdNavigation();
  field.value?.focus();
});
onBeforeUnmount(() => { alive = false; release?.(); });

/** Годится ли набранное. Правила те же, что у полей нового контейнера. */
function check(typed: string): string | null {
  const form = section === "images" ? { ...emptyForm(), image: typed } : { ...emptyForm(), image: "x", name: typed };
  const found = problemOf(draftOf(form));
  return found ? t(`containers.create.problem.${found.field}`) : null;
}

/** Отправляет имя. */
async function submit(): Promise<void> {
  const typed = name.value.trim();
  if (working.value || !typed) return;
  const wrong = check(typed);
  if (wrong) {
    problem.value = [wrong];
    return;
  }
  if (section === "images") {
    void pullImage(serverId, typed);
    emit("close");
    return;
  }
  working.value = true;
  problem.value = [];
  const refused = await createResource(serverId, section, typed);
  if (!alive) return;
  working.value = false;
  if (!refused) {
    emit("close");
    return;
  }
  problem.value = refused;
  // То же самое уже сказано в окне: второй раз под ним это не нужно.
  if (refused.length) store.setNotice(serverId, section, null);
}
</script>

<template>
  <ModalDialog :label="title" data-containers="name-dialog" @close="emit('close')">
    <form class="form" @submit.prevent="submit">
      <h2>{{ title }}</h2>
      <label class="field">
        <span>{{ label }}</span>
        <input ref="field" v-model="name" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" :placeholder="section === 'images' ? 'nginx:latest' : undefined" :readonly="working" data-containers="name-input" />
      </label>
      <div v-if="problem.length" class="problem" role="alert" data-containers="name-problem"><p v-for="line in problem" :key="line">{{ line }}</p></div>
      <div class="actions">
        <AppButton data-containers="name-cancel" @click="emit('close')">{{ t(working ? "containers.create.background" : "containers.name.cancel") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="working || !name.trim()" data-containers="name-submit">
          {{ t(working ? "containers.name.working" : section === "images" ? "containers.name.submitPull" : "containers.name.submitCreate") }}
        </AppButton>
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
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;

    & input {
      min-height: 32px;
      padding: 0 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
      font-family: var(--mono);
    }
  }

  .problem {
    display: flex;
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
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>

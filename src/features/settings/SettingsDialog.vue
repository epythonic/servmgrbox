<!-- Настройки вида, проверка серверов при невидимом окне и вход в хранилище паролей. Всё применяется сразу, кнопки «Сохранить» нет. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { Language, Theme } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { scaleLevels, useSettings } from "./store";

const emit = defineEmits<{ close: []; vault: [] }>();
const { t } = useI18n();
const settings = useSettings();

/** Имена языков пишутся на них самих: их должен узнать тот, кто не знает текущего. */
const languages: readonly { id: Language | null; name?: string }[] = [{ id: null }, { id: "ru", name: "Русский" }, { id: "en", name: "English" }];
const themes: readonly Theme[] = ["system", "light", "dark"];
const smallest = computed(() => settings.scale <= scaleLevels[0]);
/** Проверяются ли серверы, когда окна не видно; пока не выбирали, проверяются. */
const watched = computed({ get: () => settings.watchWhileHidden !== false, set: (value) => { settings.watchWhileHidden = value; } });
const largest = computed(() => settings.scale >= (scaleLevels.at(-1) ?? 100));
</script>

<template>
  <ModalDialog :label="t('settings.title')" @close="emit('close')">
    <header>
      <h1>{{ t("settings.title") }}</h1>
      <AppButton variant="quiet" icon="close" data-shell="close-settings" :label="t('settings.close')" @click="emit('close')" />
    </header>
    <div class="content">
      <fieldset>
        <legend>{{ t("settings.language") }}</legend>
        <div class="choices">
          <label v-for="item in languages" :key="item.id ?? 'system'" class="choice">
            <input v-model="settings.language" type="radio" name="language" :value="item.id" />
            <span :lang="item.id ?? undefined">{{ item.name ?? t("settings.languageSystem") }}</span>
          </label>
        </div>
      </fieldset>
      <fieldset>
        <legend>{{ t("settings.theme") }}</legend>
        <div class="choices">
          <label v-for="theme in themes" :key="theme" class="choice">
            <input v-model="settings.theme" type="radio" name="theme" :value="theme" />
            <span>{{ t(`settings.themes.${theme}`) }}</span>
          </label>
        </div>
      </fieldset>
      <fieldset>
        <legend>{{ t("settings.scale") }}</legend>
        <div class="choices">
          <AppButton icon="minus" data-shell="scale-down" :label="t('settings.scaleDown')" :disabled="smallest" @click="settings.stepScale(-1)" />
          <output aria-live="polite">{{ t("settings.percent", { value: settings.scale }) }}</output>
          <AppButton icon="plus" data-shell="scale-up" :label="t('settings.scaleUp')" :disabled="largest" @click="settings.stepScale(1)" />
          <AppButton v-if="settings.scale !== 100" variant="quiet" @click="settings.resetScale()">{{ t("settings.scaleReset") }}</AppButton>
        </div>
      </fieldset>
      <fieldset>
        <legend>{{ t("settings.watch") }}</legend>
        <label class="check">
          <input v-model="watched" type="checkbox" data-shell="watch-hidden" />
          <span>{{ t("settings.watchHidden") }}</span>
        </label>
        <p class="note">{{ t("settings.watchText") }}</p>
      </fieldset>
      <section>
        <h2>{{ t("settings.vault") }}</h2>
        <p class="note">{{ t("settings.vaultText") }}</p>
        <AppButton icon="key" data-shell="vault" @click="emit('vault')">{{ t("settings.vaultOpen") }}</AppButton>
      </section>
    </div>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  header {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: space-between;
    padding: 12px 12px 12px 20px;
    border-bottom: 1px solid var(--line);
  }

  h1 {
    font-size: 17px;
    font-weight: 600;
  }

  .content {
    display: flex;
    flex-direction: column;
    gap: 22px;
    min-height: 0;
    padding: 20px;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
  }

  legend,
  h2 {
    margin-bottom: 8px;
    padding: 0;
    font-size: 14px;
    font-weight: 600;
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .choice {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
    cursor: pointer;

    &:hover {
      background: var(--hover);
    }

    &:has(:checked) {
      border-color: var(--acc);
      background: var(--sel);
    }

    input {
      accent-color: var(--acc);
    }
  }

  .check {
    display: flex;
    gap: 8px;
    align-items: baseline;
    cursor: pointer;

    input {
      accent-color: var(--acc);
    }
  }

  output {
    min-width: 56px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }

  .note {
    margin-block: 8px;
    color: var(--muted);
  }

  section > .note {
    margin-top: 0;
    margin-bottom: 10px;
  }
}
</style>

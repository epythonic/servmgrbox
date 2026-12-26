<!--
  Справка сбоку от раздела: статья, оглавление и поиск. Разделу она не мешает и
  навигацию не держит. В узком окне ложится поверх рабочей области.
-->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { Language } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { isGeneralId, partIds, type ArticleId } from "./article";
import HelpBlocks from "./HelpBlocks.vue";
import HelpContents from "./HelpContents.vue";
import { searchArticles } from "./search";
import { useHelp } from "./store";

/** `current` — статья о разделе, который открыт рядом. */
const { current } = defineProps<{ current: ArticleId }>();
const { t, locale } = useI18n();
const help = useHelp();
const query = ref("");
/** Язык интерфейса: `vue-i18n` помнит его просто строкой. */
const language = computed<Language>(() => (locale.value === "ru" ? "ru" : "en"));
const body = useTemplateRef("body");
const heading = useTemplateRef("heading");
/** Куда вернуть фокус после закрытия. */
const opener = document.activeElement;

const articles = computed(() => help.loaded[language.value] ?? null);
const found = computed(() => (articles.value && query.value.trim() ? searchArticles(articles.value, query.value, language.value, (key) => t(key)) : null));
const shown = computed(() => (query.value.trim() ? null : help.place.article));

/** Название статьи. */
const title = (id: ArticleId): string => (isGeneralId(id) ? t(`help.titles.${id}`) : t(`sections.${id}`));

/** Части показанной статьи: у статьи о разделе с заголовками, у общей — одна без заголовка. */
const parts = computed(() => {
  const id = shown.value;
  if (!articles.value || !id) return [];
  if (isGeneralId(id)) return [{ id: null, blocks: articles.value[id] }];
  const article = articles.value[id];
  return partIds.map((part) => ({ id: part, blocks: article[part] }));
});

watch(language, (next) => { void help.load(next); }, { immediate: true });

// Новое место показано сверху, а возврат — там, где остановилось чтение.
watch([() => help.place, articles], async () => {
  query.value = "";
  await nextTick();
  body.value?.scrollTo({ top: help.place.scroll });
  heading.value?.focus({ preventScroll: true });
}, { flush: "post" });

/** Переходит к статье или, без неё, к оглавлению. */
function go(article: ArticleId | null): void {
  const scroll = body.value?.scrollTop ?? 0;
  if (article === help.place.article) query.value = "";
  else help.go(article, scroll);
}

/** Escape сначала очищает поиск, затем закрывает справку. */
function onEscape(event: KeyboardEvent): void {
  if (event.isComposing) return;
  event.preventDefault();
  if (query.value) query.value = "";
  else help.close();
}

onMounted(() => { heading.value?.focus({ preventScroll: true }); });
onBeforeUnmount(() => {
  // Фокус мог уйти в раздел: тогда закрытие справки его не трогает.
  const inside = body.value?.closest("aside")?.contains(document.activeElement);
  if (inside && opener instanceof HTMLElement && opener.isConnected) opener.focus({ preventScroll: true });
});
</script>

<template>
  <aside class="help-panel" data-help="panel" :aria-label="t('help.title')" @keydown.esc="onEscape">
    <header>
      <AppButton v-if="help.history.length" variant="quiet" icon="back" data-help="back" :label="t('help.back')" @click="help.back()" />
      <h2 ref="heading" tabindex="-1" data-help="title">{{ shown ? title(shown) : t("help.title") }}</h2>
      <AppButton v-if="help.place.article" variant="quiet" icon="menu" data-help="contents" :label="t('help.contents')" @click="go(null)" />
      <AppButton variant="quiet" icon="close" data-help="close" :label="t('help.close')" @click="help.close()" />
    </header>
    <div class="find">
      <SearchField v-model="query" :label="t('help.search')" data-help="search" />
    </div>
    <div ref="body" class="content">
      <div v-if="help.failure" class="failure" role="alert">
        <p>{{ t("help.failed", { reason: help.failure }) }}</p>
        <AppButton @click="help.load(language)">{{ t("app.retry") }}</AppButton>
      </div>
      <p v-else-if="!articles" role="status">{{ t("help.loading") }}</p>
      <template v-else>
        <button v-if="help.place.article !== current && !found" type="button" class="current" data-help="current" @click="go(current)">{{ t("help.current", { section: title(current) }) }}</button>
        <template v-if="shown">
          <section v-for="part in parts" :key="part.id ?? 'whole'" class="part" :data-help-part="part.id">
            <h3 v-if="part.id">{{ t(`help.parts.${part.id}`) }}</h3>
            <HelpBlocks :blocks="part.blocks" @go="go" />
          </section>
        </template>
        <HelpContents v-else :found="found" :query="query" @go="go" />
      </template>
    </div>
  </aside>
</template>

<style scoped>
@layer components {
  .help-panel {
    display: flex;
    flex: 0 0 380px;
    flex-direction: column;
    min-height: 0;
    border-left: 1px solid var(--line);
    background: var(--panel);
  }

  header {
    display: flex;
    flex: none;
    align-items: center;
    gap: 4px;
    padding: 8px 8px 8px 16px;
  }

  h2 {
    flex: 1;
    min-width: 0;
    font-size: 17px;
    font-weight: 600;
    overflow-wrap: anywhere;

    &:focus {
      outline: 0;
    }
  }

  .find {
    display: flex;
    flex: none;
    padding: 0 16px 10px;
    border-bottom: 1px solid var(--line);
  }

  .find :deep(.search) {
    flex: 1;
  }

  .content {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 16px;
    min-height: 0;
    padding: 14px 16px 24px;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;

    > * {
      flex: none;
    }
  }

  .part {
    display: flex;
    flex-direction: column;
    gap: 10px;

    > h3 {
      font-size: 15px;
      font-weight: 600;
    }
  }

  .current {
    padding: 8px 10px;
    border-radius: 6px;
    background: var(--sel);
    color: var(--acc);
    font-weight: 500;
  }

  .failure {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
  }

  @media (max-width: 1099px) {
    .help-panel {
      position: absolute;
      z-index: 20;
      inset: 0 0 0 auto;
      width: min(420px, 100%);
      box-shadow: var(--shadow);
    }
  }
}
</style>

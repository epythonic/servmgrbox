<!-- Оглавление справки или найденное поиском. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { isGeneralId, type ArticleId } from "./article";
import { contents, type Found } from "./search";

/** `found` — итог поиска; `null`, если ничего не ищут. */
defineProps<{ found: readonly Found[] | null; query: string }>();
const emit = defineEmits<{ go: [id: ArticleId] }>();
const { t } = useI18n();

/** Название статьи. */
const title = (id: ArticleId): string => (isGeneralId(id) ? t(`help.titles.${id}`) : t(`sections.${id}`));
</script>

<template>
  <p v-if="found" class="outcome" role="status" data-help="outcome">{{ found.length ? t("help.found", { count: found.length }, found.length) : t("help.notFound", { query }) }}</p>
  <ul v-if="found?.length" class="found" role="list">
    <li v-for="item in found" :key="item.id">
      <button type="button" :data-help-article="item.id" @click="emit('go', item.id)">
        <span class="name">{{ title(item.id) }}</span>
        <span v-if="item.excerpt" class="excerpt">{{ item.excerpt }}</span>
      </button>
    </li>
  </ul>
  <nav v-else :aria-label="t('help.contents')">
    <section v-for="group in contents" :key="group.articles[0]">
      <h3 v-if="group.id !== 'plain'">{{ group.id === "general" ? t("help.general") : t(`groups.${group.id}`) }}</h3>
      <ul role="list">
        <li v-for="id in group.articles" :key="id">
          <button type="button" :data-help-article="id" @click="emit('go', id)">{{ title(id) }}</button>
        </li>
      </ul>
    </section>
  </nav>
</template>

<style scoped>
@layer components {
  .outcome {
    color: var(--muted);
  }

  nav {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  h3 {
    padding: 0 8px 4px;
    color: var(--muted);
    font-size: 13px;
    font-weight: 600;
  }

  button {
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 100%;
    padding: 6px 8px;
    border-radius: 6px;
    overflow-wrap: anywhere;

    &:hover {
      background: var(--hover);
    }
  }

  .name {
    font-weight: 600;
  }

  .excerpt {
    color: var(--muted);
    font-size: 13px;
  }
}
</style>

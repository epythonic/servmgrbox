<!-- Шапка экрана раздела: название, пояснение под ним и место для кнопок справа. -->
<script setup lang="ts">
defineProps<{
  title: string;
  /** Строка под названием; показывается как есть. */
  subtitle?: string;
}>();
</script>

<template>
  <header class="screen-header">
    <div class="titles">
      <h1>{{ title }}</h1>
      <p v-if="subtitle" class="subtitle">{{ subtitle }}</p>
    </div>
    <div v-if="$slots.actions" class="actions"><slot name="actions" /></div>
  </header>
</template>

<style scoped>
@layer components {
  .screen-header {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    justify-content: space-between;
    gap: 8px 16px;
  }

  .titles {
    min-width: 0;
  }

  h1 {
    font-size: 20px;
    font-weight: 600;
  }

  .subtitle {
    color: var(--muted);
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }
}
</style>

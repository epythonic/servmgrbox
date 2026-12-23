<!-- Панель экрана: заголовок, место для ссылки справа от него и содержимое. -->
<script setup lang="ts">
defineProps<{ title: string }>();
</script>

<template>
  <section class="panel-box">
    <header>
      <h2>{{ title }}</h2>
      <slot name="actions" />
    </header>
    <slot />
  </section>
</template>

<style scoped>
@layer components {
  .panel-box {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
    padding: 16px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
  }

  header {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 4px 12px;
  }

  h2 {
    font-size: 14px;
    font-weight: 600;
  }
}
</style>

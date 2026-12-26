<!-- Часть формы сервера с заголовком. -->
<script setup lang="ts">
defineProps<{ title: string }>();
</script>

<template>
  <section class="form-section">
    <h3>{{ title }}</h3>
    <slot />
  </section>
</template>

<style scoped>
@layer components {
  .form-section {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  h3 {
    font-size: 14px;
    font-weight: 600;
  }
}
</style>

<!--
  Вопросы операций: мастер-пароль и ключ сервера. Вопрос ложится поверх любого
  окна, а окно под ним остаётся с тем же содержимым.
-->
<script setup lang="ts">
import HostKeyDialog from "./HostKeyDialog.vue";
import { openQuestion } from "@/shared/lib/questions";
import UnlockDialog from "./UnlockDialog.vue";
</script>

<template>
  <UnlockDialog v-if="openQuestion?.kind === 'unlock'" :setup="openQuestion.setup" @answer="openQuestion.answer" />
  <HostKeyDialog v-else-if="openQuestion" :question="openQuestion" @answer="openQuestion.answer" />
</template>

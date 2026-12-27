<!--
  Советы под причиной «сервер отклонил вход»: что сервер принимает и что
  проверить. Кем и чем входили и почему это не могло удаться, сказано выше,
  в самой причине.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { LoginAttempt } from "@/shared/api/models";
import { loginAdvice } from "@/shared/lib/login-advice";

const { attempt } = defineProps<{ attempt: LoginAttempt }>();
const { t } = useI18n();
const advice = computed(() => loginAdvice(attempt));
</script>

<template>
  <div class="rejected-login" data-shell="login-advice">
    <p>{{ t(`connect.login.accepts.${advice.accepts}`) }}</p>
    <template v-if="advice.checks.length">
      <p>{{ t("connect.login.silent") }}</p>
      <ul>
        <li v-for="check in advice.checks" :key="check" :data-login-check="check">{{ t(`connect.login.check.${check}`, { username: attempt.username }) }}</li>
      </ul>
    </template>
  </div>
</template>

<style scoped>
@layer components {
  .rejected-login {
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: 100%;
    margin-top: 4px;
    overflow-wrap: anywhere;
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding-left: 20px;
    list-style: disc;
  }
}
</style>

<script setup lang="ts">
// The logo above the hero's name, the same file as the favicon and the
// README's (assets/logo.svg).
import { withBase } from 'vitepress'
</script>

<template>
  <img class="hero-logo" :src="withBase('/logo.svg')" alt="" width="64" height="64" />
</template>

<style scoped>
.hero-logo {
  display: block;
  margin: 0 0 16px;
}
/* The hero's text is centred until it splits into two columns. */
@media (max-width: 959px) {
  .hero-logo {
    margin: 0 auto 16px;
  }
}
</style>

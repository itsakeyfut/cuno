<script setup lang="ts">
// The hero's logo: the mark with the name beside it (assets/logo-wordmark*.svg).
// It stands in for the hero's name, so the home pages set no `hero.name`.
// The theme puts `dark` on <html>; each image shows in one theme only.
import { withBase } from 'vitepress'
</script>

<template>
  <img class="cuno-hero-logo cuno-on-light" :src="withBase('/logo-wordmark.svg')" alt="cuno" height="96" />
  <img class="cuno-hero-logo cuno-on-dark" :src="withBase('/logo-wordmark-dark.svg')" alt="cuno" height="96" />
</template>

<!-- Not scoped: the rules read the theme's `dark` class on <html>, which a
     scoped style cannot reach (Vue keeps only the :global() part of such a
     selector). -->
<style>
.cuno-hero-logo {
  display: block;
  width: auto;
  height: 96px;
  margin: 0 0 24px;
}
.cuno-on-dark,
html.dark .cuno-on-light {
  display: none;
}
html.dark .cuno-on-dark {
  display: block;
}
/* The hero's text is centred until it splits into two columns. */
@media (max-width: 959px) {
  .cuno-hero-logo {
    height: 72px;
    margin: 0 auto 16px;
  }
}
</style>

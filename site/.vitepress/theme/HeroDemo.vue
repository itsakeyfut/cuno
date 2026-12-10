<script setup lang="ts">
// The recording of cuno new, build, test and run (assets/demo.tape), on the
// right of the hero's text. Muted, so that browsers let it play on its own.
import { withBase } from 'vitepress'
</script>

<template>
  <video
    class="hero-demo"
    :src="withBase('/demo.webm')"
    autoplay
    loop
    muted
    playsinline
    aria-label="A terminal running cuno new, cuno build, cuno test and cuno run"
  />
</template>

<style scoped>
.hero-demo {
  display: block;
  width: 100%;
  border-radius: 12px;
  box-shadow: var(--vp-shadow-3);
}
</style>

<style>
/* The default theme sizes the hero image as a 320px square; the recording is
   wide, so it takes the image column's width instead. */
.VPHero .image-container {
  width: min(560px, 100%);
  height: auto;
  margin: 0 auto;
  transform: none;
}
.VPHero .image-bg {
  display: none;
}
/* Below the width where the hero splits into two columns, the default theme
   pulls the image up under the navigation bar; the recording sits above
   the text instead. */
@media (max-width: 959px) {
  .VPHero .image {
    margin: 0 0 32px;
  }
}
</style>

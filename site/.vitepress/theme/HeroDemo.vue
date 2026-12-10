<script setup lang="ts">
// The recording of cuno new, build, test and run (assets/demo.tape), on the
// right of the hero's text. Muted, so that browsers let it play on its own;
// a reader who asks the system for less motion gets it paused, with
// controls to play it.
import { onMounted, ref } from 'vue'
import { useData, withBase } from 'vitepress'

const { lang } = useData()
const label = () =>
  lang.value === 'ja'
    ? 'cuno new、cuno build、cuno test、cuno run を実行する端末'
    : 'A terminal running cuno new, cuno build, cuno test and cuno run'

// The page is rendered ahead of time with autoplay on, so the video may
// already be playing when the reader's preference is known: stop it then.
const video = ref<HTMLVideoElement | null>(null)
const reduceMotion = ref(false)
onMounted(() => {
  reduceMotion.value = window.matchMedia('(prefers-reduced-motion: reduce)').matches
  if (reduceMotion.value) video.value?.pause()
})
</script>

<template>
  <video
    ref="video"
    class="hero-demo"
    :src="withBase('/demo.webm')"
    :autoplay="!reduceMotion"
    :controls="reduceMotion"
    loop
    muted
    playsinline
    :aria-label="label()"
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
   wide, so it takes its column's width instead, up to 720px when it sits
   above the text on a narrower screen. */
.VPHero .image-container {
  width: min(720px, 100%);
  height: auto;
  margin: 0 auto;
  transform: none;
}
/* With two columns, the recording takes the larger share of the width, so
   its text is readable, and is centred against the hero's text rather than
   level with its top. */
@media (min-width: 960px) {
  .VPHero.has-image .container {
    align-items: center;
  }
  /* The theme's own rules here are scoped, which makes them more specific
     than these, and let the text grow into the whole row; !important and
     fixed shares are what give the recording its column. */
  .VPHero.has-image .main {
    flex: 0 0 44% !important;
    width: auto !important;
    max-width: none !important;
  }
  .VPHero.has-image .image {
    flex: 1 1 0 !important;
    min-width: 0;
    margin: 0 0 0 40px !important;
  }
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

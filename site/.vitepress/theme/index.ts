// The default theme, with the logo and the terminal recording in the home
// page's hero.
import DefaultTheme from 'vitepress/theme'
import { h } from 'vue'
import HeroDemo from './HeroDemo.vue'
import HeroLogo from './HeroLogo.vue'

export default {
  extends: DefaultTheme,
  Layout: () =>
    h(DefaultTheme.Layout, null, {
      'home-hero-info-before': () => h(HeroLogo),
      'home-hero-image': () => h(HeroDemo),
    }),
}

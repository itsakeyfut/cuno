// The default theme, with the logo and the terminal recording in the home
// page's hero, the news list laid out as cards, and its labels colored and
// filterable.
import DefaultTheme from 'vitepress/theme'
import './news.css'
import { h } from 'vue'
import HeroDemo from './HeroDemo.vue'
import HeroLogo from './HeroLogo.vue'
import NewsLabels from './NewsLabels.vue'

export default {
  extends: DefaultTheme,
  Layout: () =>
    h(DefaultTheme.Layout, null, {
      'home-hero-info-before': () => h(HeroLogo),
      'home-hero-image': () => h(HeroDemo),
      'doc-after': () => h(NewsLabels),
    }),
}

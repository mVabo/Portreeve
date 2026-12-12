import type { Theme } from 'vitepress'
import DefaultTheme from 'vitepress/theme'
import ReleaseList from './components/ReleaseList.vue'
import ReleaseMeta from './components/ReleaseMeta.vue'
import Screenshot from './components/Screenshot.vue'
import './custom.css'

export default {
  extends: DefaultTheme,
  enhanceApp({ app }) {
    app.component('Screenshot', Screenshot)
    app.component('ReleaseList', ReleaseList)
    app.component('ReleaseMeta', ReleaseMeta)
  },
} satisfies Theme

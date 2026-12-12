import { defineConfig } from 'cf/config'

// The site is plain files: `npm run deploy` builds them with VitePress and
// uploads .vitepress/dist as a Worker that only serves static assets.
export default defineConfig({
  worker: {
    name: 'portreeve',
    compatibilityDate: '2026-12-12',
    assets: {
      // An address that matches no page gets VitePress's 404.html.
      notFoundHandling: '404-page',
    },
  },
})

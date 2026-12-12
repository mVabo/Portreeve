import { readdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vitepress'
import { compareVersions } from './versions'

const repo = 'https://github.com/mVabo/Portreeve'
const base = '/Portreeve/'

// One sidebar entry per file in releases/, newest first. The releases index
// page is built from the same files by releases/releases.data.ts.
const releases = readdirSync(fileURLToPath(new URL('../releases', import.meta.url)))
  .filter((file) => /^v\d.*\.md$/.test(file))
  .map((file) => file.replace(/\.md$/, ''))
  .sort((a, b) => compareVersions(b, a))

export default defineConfig({
  lang: 'en-GB',
  title: 'Portreeve',
  description: 'A fast, native container manager for Docker Engine, Moby and Colima',
  base,
  cleanUrls: true,
  lastUpdated: false,

  head: [['link', { rel: 'icon', type: 'image/png', href: `${base}logo.png` }]],

  themeConfig: {
    logo: { src: '/logo.png', alt: '' },

    nav: [
      { text: 'Docs', link: '/docs/install', activeMatch: '^/docs/' },
      { text: 'Releases', link: '/releases/', activeMatch: '^/releases/' },
    ],

    sidebar: {
      '/docs/': [
        {
          text: 'Documentation',
          items: [
            { text: 'Install', link: '/docs/install' },
            { text: 'Engines', link: '/docs/engines' },
            { text: 'Containers', link: '/docs/containers' },
            { text: 'Configuration', link: '/docs/configuration' },
            { text: 'Shortcuts', link: '/docs/shortcuts' },
            { text: 'Command line', link: '/docs/command-line' },
            { text: 'Demo engine', link: '/docs/demo-engine' },
            { text: 'Building from source', link: '/docs/building' },
          ],
        },
      ],
      '/releases/': [
        {
          text: 'Releases',
          items: [
            { text: 'All releases', link: '/releases/' },
            ...releases.map((version) => ({ text: version, link: `/releases/${version}` })),
          ],
        },
      ],
    },

    socialLinks: [{ icon: 'github', link: repo }],

    search: { provider: 'local' },

    editLink: {
      pattern: `${repo}/edit/main/website/:path`,
      text: 'Edit this page on GitHub',
    },

    footer: {
      message: `Released under the <a href="${repo}/blob/main/LICENSE">Apache License 2.0</a>.`,
    },
  },
})

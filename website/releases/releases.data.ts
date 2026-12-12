// How to add release notes
//
// 1. Copy the newest file in this folder to `v<version>.md`, for example
//    `v0.3.0.md`. The file name is the git tag of the release.
// 2. Set `date` (YYYY-MM-DD) and `summary` (one line, shown in the list) in
//    the frontmatter, change the heading to the new tag, and write the notes
//    below it. Keep the `<ReleaseMeta />` line: it prints the date and the
//    link to https://github.com/mVabo/Portreeve/releases/tag/<tag>.
//
// That is all. The list on /releases/ is built from these files by this
// loader, and the sidebar by .vitepress/config.ts, both newest first. A dev
// server that is already running has to be restarted to show the new sidebar
// entry.
import { createContentLoader } from 'vitepress'
import { compareVersions } from '../.vitepress/versions'

export interface Release {
  version: string
  url: string
  date: string
  summary: string
}

declare const data: Release[]
export { data }

export default createContentLoader('releases/v*.md', {
  transform(pages): Release[] {
    return pages
      .map((page) => {
        const version = page.url.replace(/\.html$/, '').split('/').filter(Boolean).pop()!
        const { date, summary } = page.frontmatter
        if (!date) throw new Error(`releases/${version}.md has no date in its frontmatter`)
        return {
          version,
          url: page.url,
          date: new Date(date).toISOString().slice(0, 10),
          summary: summary ?? '',
        }
      })
      .sort((a, b) => compareVersions(b.version, a.version))
  },
})

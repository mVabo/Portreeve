// Copies the logo and the screenshots from the repository into public/, so the
// site uses the same files as the README without a second copy in git.
// Runs before `npm run dev` and `npm run build`; public/logo.png and
// public/screenshots are gitignored.
import { cpSync, existsSync, mkdirSync, readdirSync, rmSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const website = join(dirname(fileURLToPath(import.meta.url)), '..')
const repo = join(website, '..')
const pub = join(website, 'public')

const sources = [
  { from: join(repo, 'assets', 'logo.png'), to: join(pub, 'logo.png') },
  { from: join(repo, 'docs', 'screenshots'), to: join(pub, 'screenshots') },
]

mkdirSync(pub, { recursive: true })
for (const { from, to } of sources) {
  if (!existsSync(from)) {
    console.error(`copy-assets: ${from} is missing`)
    process.exit(1)
  }
  rmSync(to, { recursive: true, force: true })
  cpSync(from, to, { recursive: true, filter: (src) => !src.endsWith('.DS_Store') })
}

const shots = readdirSync(join(pub, 'screenshots'), { recursive: true }).filter((f) =>
  f.endsWith('.jpg'),
)
console.log(`copy-assets: logo.png and ${shots.length} screenshots copied to public/`)

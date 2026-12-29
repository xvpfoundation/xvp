// Builds the site into dist, or into SITE_OUT. With --published-media it takes the videos that are
// published instead of encoding them.
import {
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { fileURLToPath } from 'node:url'
import { buildMedia, writeFilmSizes, writePreviews } from './media.mjs'
import { restorePublishedMedia } from './published-media.mjs'
import { askGitHub } from './contributors.mjs'
import { readNetwork } from './network.mjs'
import { platforms } from './platforms.mjs'
import { errors, pages } from './pages.mjs'
import { discoveryFiles, metadata, skillFiles } from './seo.mjs'
import { buildSync } from 'esbuild'
import { render } from './lib/layout.mjs'
import { runtime } from './lib/runtime.mjs'
import { out } from './lib/out.mjs'
import { hasMarkdown, markdownPage } from './lib/plain.mjs'
import { newest, searchFiles } from './lib/reference.mjs'

process.chdir(fileURLToPath(new URL('.', import.meta.url)))
const sdk = '../../dist-web'
if (!existsSync(sdk + '/index.js')) {
  execFileSync('npm', ['run', 'pack:web'], { cwd: '../..', stdio: 'inherit' })
}
const player = await runtime(sdk, out, process.argv.includes('--published-media'))
rmSync(out, { recursive: true, force: true })
cpSync('src', out, { recursive: true })
// A preview has its results in another place.
const { file: results } = readNetwork() ?? {}
if (results) {
  cpSync('../../lab/compare/METHOD.md', `${out}/network-method.txt`)
  for (const end of ['.csv', '.json'])
    cpSync(results.replace(/\.csv$/, end), `${out}/network` + end)
}
// One stylesheet for every page, and one for each page that needs more.
buildSync({
  entryPoints: [
    { in: 'styles/site.css', out: 'site' },
    { in: 'scripts/site.js', out: 'site' },
    ...readdirSync('styles/pages').map((name) => ({
      in: 'styles/pages/' + name,
      out: 'pages/' + name.replace('.css', ''),
    })),
  ],
  outdir: out,
  bundle: true,
  minify: true,
  format: 'esm',
  external: ['/fonts/*'],
  target: ['chrome123', 'edge123', 'firefox128', 'safari17.5'],
})
for (const name of ['index.js', 'player.js', 'assets', 'codecs', 'LICENSE', 'RUST-NOTICES.txt']) {
  cpSync(sdk + '/' + name, `${out}/sdk/` + name, { recursive: true })
}
player.write()
if (process.argv.includes('--published-media')) await restorePublishedMedia()
else buildMedia()
writeFilmSizes()
writePreviews()
const notice = readFileSync(sdk + '/codec-notice.html', 'utf8')
  .match(/<main>[^]*?(<h1>[^]*?)<\/main>/)[1]
  .replaceAll('href="./', 'href="/sdk/')
cpSync('node_modules/lucide/LICENSE', `${out}/lucide-license.txt`)

const codecNotices = readdirSync(`${out}/sdk/codecs`).filter((name) => name.endsWith('.txt'))
const notices = [
  'LICENSE',
  'RUST-NOTICES.txt',
  ...codecNotices.sort().map((name) => 'codecs/' + name),
]
  .map((file) => readFileSync(`${out}/sdk/` + file, 'utf8'))
  .join('\n\n')
writeFileSync(`${out}/sdk/notices.txt`, notices)
discoveryFiles(pages, errors)
skillFiles()

/** Short addresses that people guess or shorten to. Each leads to the real page. */
const shortcuts = {
  features: 'platforms/features',
  roadmap: 'platforms/roadmap',
  foundation: 'about',
  download: 'downloads',
  codecs: 'formats',
  brand: 'guide',
  ...Object.fromEntries(platforms.map(({ id }) => [id, `platforms/${id}`])),
}
for (const [from, to] of Object.entries(shortcuts)) {
  if (pages[from] || !pages[to]) throw new Error(`The shortcut /${from}/ to /${to}/ is wrong.`)
}
/** Pages that became a part of another one. */
const moved = { sponsors: 'about/#sponsors', contributors: 'about/#contributors' }
writeFileSync(
  `${out}/_redirects`,
  Object.entries(shortcuts)
    .flatMap(([from, to]) => [`/${from} /${to}/ 301`, `/${from}/ /${to}/ 301`])
    .concat(
      Object.entries(moved).flatMap(([from, to]) => [
        `/${from} /${to} 301`,
        `/${from}/ /${to} 301`,
      ]),
    )
    .concat(newest())
    .join('\n') + '\n',
)
// Where search engines can find the foundation.
const profiles = [
  'https://github.com/xvpfoundation',
  'https://x.com/xvpfoundation',
  'https://www.linkedin.com/company/xvpfoundation/',
  'https://facebook.com/xvpfoundation',
  'https://instagram.com/xvpfoundation',
]

// The Worker has this list too, for when GitHub does not answer it.
const contributors = await askGitHub(process.env.GITHUB_TOKEN).catch((error) => {
  console.warn(`No contributors in this build: ${error.message}. The Worker asks again.`)
  return []
})
writeFileSync('.cache/contributors.js', `export default ${JSON.stringify(contributors)}\n`)

// What a page can use when its body is a function: things that exist only now.
const context = { out, notice, pages, contributors }

/** The server error page has to work while no other file can be fetched. */
const alone = (html) =>
  html
    .replace(
      /<link rel="stylesheet" href="(.*?)">/g,
      (_, file) => `<style>${readFileSync(out + file, 'utf8')}</style>`,
    )
    .replace(
      /"\/guide\/(svg\/[^"]+\.svg)"/g,
      (_, file) =>
        `"data:image/svg+xml;base64,${readFileSync('../../brand/' + file).toString('base64')}"`,
    )
    // It has no script, and only a script can handle a transition that the browser gives up.
    .replace(/@view-transition\s*{.*?}/gs, '')
    .replace(/<link rel="preload".*?>\n|<script type="module".*?<\/script>\n?/g, '')

/** Styles and scripts carry a mark of their content, so a browser can keep them for good. */
const marked = new Set()
const version = (file) => {
  const hash = createHash('sha256')
    .update(readFileSync(out + file))
    .digest('hex')
  return `${file}?v=${hash.slice(0, 10)}`
}
const mark = (html) =>
  html.replace(
    /(<link rel="stylesheet" href="|<script type="module" src=")(\/[^"?]+)"/g,
    (_, start, file) => {
      if (file === '/sdk/player.js') return start + player.root + '/player.js"'
      marked.add(file)
      return `${start}${version(file)}"`
    },
  )

for (const [slug, page] of Object.entries(pages)) {
  const error = Object.hasOwn(errors, slug)
  const body = typeof page.body === 'function' ? page.body(context) : page.body
  let head = error ? '<meta name="robots" content="noindex">' : metadata(slug, pages, profiles)
  // The controls import the engine only on play. Its contents can change on their own.
  if (
    page.scripts?.includes('/sdk/player.js') ||
    page.scripts?.includes('/platforms.js') ||
    slug === 'articles/how-video-works'
  ) {
    const imports = { '/sdk/index.js': player.root + '/index.js' }
    head += `\n<script type="importmap">${JSON.stringify({ imports })}</script>`
  }
  const html = render({ slug, page: { ...page, body }, pages, head })
  const ids = [...html.matchAll(/ id="([^"]+)"/g)].map(([, id]) => id)
  const twice = ids.find((id, index) => ids.indexOf(id) !== index)
  if (twice) throw new Error(`/${slug}/ has the id ${twice} twice.`)
  if (!error) mkdirSync(`${out}/${slug}`, { recursive: true })
  writeFileSync(error ? `${out}/${slug}.html` : `${out}/${slug}/index.html`, mark(html))
  if (hasMarkdown(slug)) writeFileSync(`${out}/${slug}/index.md`, markdownPage(slug, page, body))
  if (slug === '500')
    writeFileSync('.cache/server-error.js', `export default ${JSON.stringify(alone(html))}\n`)
}
for (const [file, text] of searchFiles()) writeFileSync(`${out}/${file}`, text)
writeFileSync(
  `${out}/_headers`,
  ['/fonts/*', '/sdk/build/*', ...[...marked].toSorted()]
    .map((path) => `${path}\n  Cache-Control: public, max-age=31536000, immutable\n`)
    .join(''),
)

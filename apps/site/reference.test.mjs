import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { pieces } from './lib/code.mjs'
import { read, versions } from './lib/reference.mjs'
import { local } from './origin.mjs'

const sdks = ['web', 'apple', 'android']
const text = (html) =>
  html
    .replace(/<[^>]+>/g, '')
    .replaceAll('&lt;', '<')
    .replaceAll('&gt;', '>')
    .replaceAll('&quot;', '"')
    .replaceAll('&amp;', '&')
const packed = (words) => words.replace(/\s+/g, '')

test('every public name is on its page with its whole declaration', () => {
  for (const sdk of sdks) {
    for (const version of versions(sdk)) {
      const book = read(sdk, version)
      assert.ok(book.symbols.length > 500, sdk)
      const pages = new Map()
      for (const symbol of book.symbols) {
        const [path, place] = book.href(symbol).split('#')
        if (!pages.has(path)) {
          const html = readFileSync(`dist${path}index.html`, 'utf8')
          pages.set(path, { html, words: packed(text(html)) })
        }
        const { html, words } = pages.get(path)
        const declaration = symbol.declaration.map(([part]) => part).join('')
        assert.ok(words.includes(packed(declaration)), `${sdk} ${symbol.id}: ${declaration}`)
        if (place) assert.ok(html.includes(`id="${place}"`), `${sdk} ${symbol.id}`)
      }
    }
  }
})

test('an address without a version leads to the newest one', async () => {
  for (const sdk of sdks) {
    const base = `/docs/${sdk}/reference/`
    const newest = `${base}${versions(sdk)[0]}/`
    const to = async (path) => {
      const response = await fetch(local + path, { redirect: 'manual' })
      assert.equal(response.status, 302, path)
      return new URL(response.headers.get('location'), local).pathname
    }
    assert.equal(await to(base), newest)
    const type = [...read(sdk, versions(sdk)[0]).pages.keys()][0]
    assert.equal(await to(`${base}latest/${type}/`), `${newest}${type}/`)
  }
})

test('versions stand side by side, and an older one leads to the newest', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'xvp-reference-'))
  t.after(() => rmSync(folder, { recursive: true }))
  cpSync('reference', folder, { recursive: true })
  mkdirSync(folder + '/web', { recursive: true })
  const [now] = versions('web')
  const file = JSON.parse(readFileSync(`reference/web/${now}.json`))
  // A later version without one function, and with ten in its number, so that text order is wrong.
  const gone = file.symbols.find(({ id }) => id === 'setFFmpeg')
  file.symbols = file.symbols.filter((symbol) => symbol !== gone)
  for (const later of ['99.2.0', '99.10.0'])
    writeFileSync(`${folder}/web/${later}.json`, JSON.stringify({ ...file, version: later }))
  const script = `
    import { reference, versions, newest } from './lib/reference.mjs'
    const pages = reference('web')
    const pick = (slug) => ({ body: pages[slug]?.body, indexed: pages[slug]?.indexed })
    console.log(JSON.stringify({
      versions: versions('web'),
      newest: newest()[0],
      old: pick('docs/web/reference/${now}/createPlayer'),
      late: pick('docs/web/reference/99.10.0/createPlayer'),
      gone: pick('docs/web/reference/${now}/setFFmpeg'),
      missing: pages['docs/web/reference/99.10.0/setFFmpeg'] === undefined,
    }))`
  const found = JSON.parse(
    execFileSync('node', ['--input-type=module', '-e', script], {
      env: { ...process.env, SITE_REFERENCE: folder },
      maxBuffer: 1 << 28,
    }),
  )
  assert.deepEqual(found.versions.slice(0, 2), ['99.10.0', '99.2.0'])
  assert.equal(found.newest, '/docs/web/reference /docs/web/reference/99.10.0/ 302')
  assert.equal(found.late.indexed, true)
  assert.doesNotMatch(found.late.body, /class="only older"/)
  assert.equal(found.old.indexed, false)
  assert.match(
    found.old.body,
    /older">.*<a href="\/docs\/web\/reference\/99\.10\.0\/createPlayer\/"/,
  )
  assert.match(found.old.body, /<a href="\/docs\/web\/reference\/99\.2\.0\/createPlayer\/">/)
  // What a later version does not have leads to its first page.
  assert.ok(found.missing)
  assert.match(found.gone.body, /older">.*<a href="\/docs\/web\/reference\/99\.10\.0\/">/)
})

test('each language is colored by its own grammar', () => {
  const kinds = (language, source, around) =>
    Object.fromEntries(
      pieces(language, source, around).flatMap(({ text: words, name }) =>
        words
          .split(/[\s(){}:,.=]+/)
          .filter(Boolean)
          .map((word) => [word, name]),
      ),
    )
  const swift = kinds('swift', 'guard let url = URL(string: "a") else { return } // when')
  assert.equal(swift.guard, 'k')
  assert.equal(swift.URL, 't')
  assert.equal(swift.string, undefined)
  assert.equal(swift['"a"'], 's')
  assert.equal(swift.when, 'c')
  const kotlin = kinds('kotlin', 'val guard = when (state) { is Failed -> 1.5f }')
  assert.equal(kotlin.val, 'k')
  assert.equal(kotlin.guard, undefined)
  assert.equal(kotlin.when, 'k')
  assert.equal(kotlin.Failed, 't')
  const types = kinds('typescript', 'readonly duration: number', 'interface X {')
  assert.equal(types.readonly, 'k')
  assert.equal(types.duration, undefined)
  assert.equal(types.number, 't')
})

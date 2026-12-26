import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import test from 'node:test'
import { latest, releases } from './data/releases.mjs'
import { parse } from './lib/markdown.mjs'
import { hasMarkdown, plain } from './lib/plain.mjs'
import { site } from './lib/site.mjs'
import { local } from './origin.mjs'

const slugs = readdirSync('dist', { recursive: true })
  .filter((file) => file.endsWith('/index.html'))
  .map((file) => file.slice(0, -'/index.html'.length))
  .filter(hasMarkdown)
const withoutCode = (text) => text.replace(/^```[^]*?^```/gm, '').replace(/`[^`\n]+`/g, '')
const decoded = (html) =>
  html
    .replace(/<[^>]+>/g, '')
    .replaceAll('&lt;', '<')
    .replaceAll('&gt;', '>')
    .replaceAll('&quot;', '"')
    .replaceAll('&amp;', '&')
/** Whether a whole address of this site leads to a file that the build made. */
const exists = (url) => {
  const { pathname } = new URL(url)
  return existsSync(`dist${decodeURI(pathname)}${pathname.endsWith('/') ? 'index.html' : ''}`)
}
const links = (text) =>
  [...text.matchAll(/https:\/\/xvpfoundation\.com[^\s()`]*[^\s()`.,]/g)].map(([url]) => url)

test('the Markdown of a page has all of its code, and links that lead somewhere', () => {
  assert.ok(slugs.length > 400)
  for (const slug of slugs) {
    const page = readFileSync(`dist/${slug}/index.html`, 'utf8').split('<main')[1]
    const text = readFileSync(`dist/${slug}/index.md`, 'utf8')
    assert.equal(withoutCode(text).match(/^# /gm)?.length, 1, slug)
    for (const [, code] of page.matchAll(/<pre\b[^>]*><code>([^]*?)<\/code>/g))
      assert.ok(text.includes('\n' + decoded(code).trim() + '\n```'), `${slug}: ${code}`)
    assert.equal(text.match(/^```\w+$/gm)?.length ?? 0, page.match(/<pre\b/g)?.length ?? 0, slug)
    assert.doesNotMatch(withoutCode(text), /(?<!\\)<|\[object|&\w+;/, slug)
    for (const url of links(withoutCode(text))) assert.ok(exists(url), `${slug}: ${url}`)
  }
})

test('lists, tables and folded parts keep their order in Markdown', () => {
  const html = `<h1>Name</h1><button>Copy</button><p>One <a href="/docs/web/#seek">two</a> <a href="#here">3 &lt; 4</a></p>
    <h2 id="here">Part</h2><ul><li><h3>First</h3><p>Text</p></li><li><a href="/news/"><strong>News</strong><span>Posts</span></a></li></ul>
    <details><summary>More</summary><p>Inside</p></details><dl><div><dt>Size</dt><dd><code>a|b</code></dd></div></dl>
    <table><tr><th>A</th><td>x|y</td></tr></table>`
  assert.equal(
    plain('docs', html),
    `# Name

One [two](${site}/docs/web/index.md#seek) [3 \\< 4](#here)

## Part

- **First**: Text
- [**News**](${site}/news/): Posts

### More

Inside

- **Size**: \`a|b\`

| A | x\\|y |
| --- | --- |`,
  )
  assert.throws(() => plain('docs', '<p>One<div>two</p>'), /closes nothing/)
})

test('a page answers in Markdown only to whoever asks for it', async () => {
  const type = async (path, accept) => {
    const response = await fetch(local + path, { headers: { Accept: accept } })
    assert.match(response.headers.get('vary'), /Accept/, path)
    return response.headers.get('content-type')
  }
  const browser = 'text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8'
  for (const [path, accept, expected] of [
    ['/docs/web/', 'text/markdown', /markdown/],
    ['/docs/web/', 'text/markdown, text/html, */*', /markdown/],
    ['/docs/web/reference/latest/createPlayer/', 'text/markdown', /markdown/],
    ['/docs/web/', 'text/html, text/markdown;q=0.5', /html/],
    ['/docs/web/', 'text/html, text/markdown;q=0', /html/],
    ['/docs/web/', browser, /html/],
    ['/docs/web/', '*/*', /html/],
    // This one has no Markdown.
    ['/news/', 'text/markdown', /html/],
  ])
    assert.match(await type(path, accept), expected, `${path} ${accept}`)
})

test('the skill is the one of the repository, for this version, and its links work', async () => {
  const file = readFileSync('../../skills/xvp/SKILL.md')
  const text = file.toString()
  const index = await (await fetch(local + '/.well-known/agent-skills/index.json')).json()
  const [skill] = index.skills
  const served = await fetch(local + skill.url)
  assert.match(served.headers.get('content-type'), /text\/markdown/)
  assert.ok(Buffer.from(await served.arrayBuffer()).equals(file))
  assert.equal(skill.digest, 'sha256:' + createHash('sha256').update(file).digest('hex'))
  assert.equal(skill.description, parse(text).data.description)
  assert.ok(skill.description.length <= 1024)

  for (const url of links(text)) assert.ok(exists(url), url)
  for (const [version] of text.matchAll(/\d+\.\d+\.\d+/g)) assert.equal(version, latest.version)
  const from = `${releases}/download/v${latest.version}/`
  for (const id of ['web', 'android']) assert.ok(text.includes(from + latest.sdks[id].file), id)
  assert.ok(text.includes(latest.sdks.android.install))
  assert.ok(
    text.includes(
      latest.sdks.apple.install.replace(/\s+/g, ' ').replace(/\( | \)/g, (a) => a.trim()),
    ),
  )
})

test('llms.txt leads to Markdown where a page has it', () => {
  const text = readFileSync('dist/llms.txt', 'utf8')
  for (const url of links(text)) assert.ok(exists(url), url)
  for (const slug of ['docs', 'docs/web', 'docs/apple', 'docs/android', 'docs/agents', 'formats'])
    assert.ok(text.includes(`](${site}/${slug}/index.md)`), slug)
})

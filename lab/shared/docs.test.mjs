import assert from 'node:assert/strict'
import { existsSync, globSync, readFileSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../../', import.meta.url))
const guides = [
  '*.md',
  'docs/**/*.md',
  '.github/*.md',
  '*/CONTRIBUTING.md',
  '*/*/CONTRIBUTING.md',
  'apps/README.md',
  'apps/*/README.md',
  'packages/*/README.md',
  'packages/*/docs/*.md',
  'packages/xvp-web/src/README.md',
  'lab/README.md',
  'lab/apple/compat/README.md',
  'samples/*/README.md',
  'brand/README.md',
  'codecs/*.md',
]

function markdown(file) {
  return readFileSync(file, 'utf8').replace(/^```[^]*?^```/gm, '')
}

function hasHeading(file, anchor) {
  const headings = markdown(file).matchAll(/^#+ (.+)$/gm)
  return Array.from(headings, ([, text]) =>
    text
      .toLowerCase()
      .replace(/[^\p{L}\p{N}_ -]/gu, '')
      .replaceAll(' ', '-'),
  ).includes(anchor)
}

test('local guide links resolve to files, directories and Markdown headings', () => {
  const broken = []
  for (const guide of globSync(guides, { cwd: root })) {
    const file = join(root, guide)
    for (const [, href] of markdown(file).matchAll(/\]\(([^\s)]+)\)/g)) {
      if (/^<?[a-z]+:/i.test(href)) continue
      const [path, anchor] = decodeURIComponent(href).split('#')
      const target = path ? resolve(dirname(file), path) : file
      if (
        relative(root, target).startsWith('..') ||
        !existsSync(target) ||
        (anchor && target.endsWith('.md') && !hasHeading(target, anchor))
      ) {
        broken.push(guide + ' → ' + href)
      }
    }
  }
  assert.deepEqual(broken, [])
})

// Whoever copies code out of the README of the Android SDK gets code that compiles, because
// all of it is in the tests of the package.
test('the Kotlin code in the Android README is code that the build compiles', () => {
  const compiled = globSync('packages/xvp-android/*/src/{test,androidTest}/kotlin/**/*.kt', {
    cwd: root,
  })
    .map((file) => '\n' + readFileSync(join(root, file), 'utf8'))
    .join('')
  const readme = readFileSync(join(root, 'packages/xvp-android/README.md'), 'utf8')
  const blocks = Array.from(readme.matchAll(/^```kotlin\n([^]*?)^```$/gm), ([, code]) => code)
  const isCompiled = (block) =>
    [0, 4, 8, 12].some((deep) =>
      compiled.includes('\n' + block.replace(/^(?=.)/gm, ' '.repeat(deep))),
    )
  assert.ok(blocks.length > 0)
  assert.deepEqual(
    blocks.filter((block) => !isCompiled(block)),
    [],
  )
})

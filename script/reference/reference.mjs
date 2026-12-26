// Reads the public API of each SDK, with its documentation, out of the code. The website makes
// its reference from the result, apps/site/reference/<sdk>/<version>.json.
//
//   npm run reference -- [web] [apple] [android] [--check] [--missing]
//
// It writes nothing for a version that is released, because the code moves on after that.
// --check never writes. It fails if something has no documentation, if a released version
// changed, or if the files of the next version are not what the code says. --missing lists what
// has no documentation.
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { android } from './android.mjs'
import { apple } from './apple.mjs'
import { web } from './web.mjs'

process.chdir(fileURLToPath(new URL('../..', import.meta.url)))
const readers = { web, apple, android }
const flags = new Set(process.argv.slice(2).filter((word) => word.startsWith('--')))
const named = process.argv.slice(2).filter((word) => !word.startsWith('--'))
const unknown = named.filter((name) => !readers[name])
if (unknown.length) throw new Error('No such SDK: ' + unknown.join(', '))

const version = /^version = "(.+)"$/m.exec(readFileSync('Cargo.toml', 'utf8'))[1]
// The package takes its engine from the last release. Not every copy of the repository has the tags.
const isReleased = readFileSync('Package.swift', 'utf8').includes(`/v${version}/`)
const git = (...words) => execFileSync('git', words, { encoding: 'utf8', maxBuffer: 1 << 28 })

/** Items whose name and type say all there is. */
const plain = ({ kind, name }) =>
  kind === 'constructor' || (kind === 'object' && name === 'Companion')

const problems = []
for (const sdk of named.length ? named : Object.keys(readers)) {
  const symbols = await readers[sdk]()
  const ids = new Set(symbols.map(({ id }) => id))
  if (ids.size !== symbols.length) {
    const seen = new Set()
    const twice = symbols.filter(({ id }) => seen.has(id) || !seen.add(id))
    throw new Error(`${sdk}: the same name for several symbols: ${twice.map(({ id }) => id)}`)
  }
  // What is not ours stays plain text, so that no link leads nowhere.
  const known = (text) =>
    text.replace(
      /\[((?:[^\]\\]|\\.)*)\]\(ref:([^\s()]*(?:\([^\s()]*\)[^\s()]*)*)\)/g,
      (all, label, id) => (ids.has(id) ? all : label.startsWith('`') ? label : '`' + label + '`'),
    )
  for (const symbol of symbols) {
    if (symbol.text) symbol.text = fenced(symbol.text)
    symbol.declaration.at(-1)[0] = symbol.declaration.at(-1)[0].trimEnd()
    symbol.declaration = join(
      symbol.declaration.map(([text, id]) =>
        ids.has(id) && id !== symbol.id ? [text, id] : [text],
      ),
    )
    for (const key of ['text', 'returns']) if (symbol[key]) symbol[key] = known(symbol[key])
    for (const list of [symbol.params, symbol.throws])
      for (const one of list ?? []) one.text = known(one.text)
    for (const key of Object.keys(symbol))
      if (symbol[key] == null || symbol[key] === '') delete symbol[key]
  }
  const missing = symbols.filter((symbol) => !symbol.text && !plain(symbol))
  console.log(`${sdk}: ${symbols.length} symbols, ${missing.length} without documentation`)
  if (flags.has('--missing')) for (const { kind, id } of missing) console.log(`  ${kind} ${id}`)

  if (flags.has('--check') && missing.length)
    problems.push(
      `${sdk}: without documentation:\n${missing.map(({ id }) => '  ' + id).join('\n')}`,
    )
  if (isReleased) continue

  const file = `apps/site/reference/${sdk}/${version}.json`
  const body = JSON.stringify({ sdk, version, symbols }, null, 1) + '\n'
  if (!flags.has('--check')) {
    mkdirSync(`apps/site/reference/${sdk}`, { recursive: true })
    writeFileSync(file, body)
    continue
  }
  if (!existsSync(file) || readFileSync(file, 'utf8') !== body)
    problems.push(
      `${file} is not what the code says. Run npm run reference -- ${sdk}, and read what changed.`,
    )
}

if (isReleased && !flags.has('--check'))
  console.log(
    `Wrote nothing, because ${version} is released. The next version gets a new reference.`,
  )

// Whoever uses an older version reads its reference as it was.
if (flags.has('--check'))
  for (const tag of git('tag', '--list', 'v*').split('\n').filter(Boolean))
    for (const file of git('ls-tree', '-r', '--name-only', tag, 'apps/site/reference').split(
      '\n',
    )) {
      if (!file.endsWith(`/${tag.slice(1)}.json`)) continue
      if (!existsSync(file) || readFileSync(file, 'utf8') !== git('show', `${tag}:${file}`))
        problems.push(
          `${file} belongs to the release ${tag} and cannot change. Take it from ${tag} again.`,
        )
    }
if (problems.length) {
  console.error(problems.join('\n'))
  process.exit(1)
}

/** Code that is only indented gets fences, so the website has one kind to read. */
function fenced(text) {
  if (text.includes('```')) return text
  return text.replace(
    /(?<=\n\s*\n)(?: {4}.*(?:\n\s*(?=\n {4}))*(?:\n|$))+/g,
    (block) => '```\n' + block.trimEnd().replace(/^ {4}/gm, '') + '\n```\n',
  )
}

/** Neighbors without a link become one part. */
function join(parts) {
  const all = []
  for (const part of parts) {
    if (part.length === 1 && all.at(-1)?.length === 1) all.at(-1)[0] += part[0]
    else all.push([...part])
  }
  return all.map(([text, ...id]) => [text.replace(/\n{2,}/g, '\n'), ...id])
}

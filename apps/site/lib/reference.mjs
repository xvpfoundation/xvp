// The API reference. script/reference reads it out of the code of each SDK into
// reference/<sdk>/<version>.json, and this turns each file into pages.
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { latest } from '../data/releases.mjs'
import { colored, pieces } from './code.mjs'
import { inline, markdown } from './markdown.mjs'
import { asMarkdown, escape, number } from './ui.mjs'

// SITE_REFERENCE names another folder, for the tests.
const folder = process.env.SITE_REFERENCE
  ? pathToFileURL(process.env.SITE_REFERENCE + '/')
  : new URL('../reference/', import.meta.url)
const languages = { web: 'typescript', apple: 'swift', android: 'kotlin' }

/** The versions of an SDK that have a reference, the newest first. */
export const versions = (sdk) =>
  existsSync(new URL(sdk, folder))
    ? readdirSync(new URL(sdk, folder))
        .map((file) => file.replace(/\.json$/, ''))
        .sort((a, b) => b.localeCompare(a, 'en', { numeric: true }))
    : []

// Without a prototype: "constructor" is a kind, too.
const types = {
  __proto__: null,
  class: 'Classes',
  struct: 'Structures',
  interface: 'Interfaces',
  protocol: 'Protocols',
  enum: 'Enumerations',
  object: 'Objects',
  annotation: 'Annotations',
  type: 'Types',
  typealias: 'Type aliases',
}
const members = {
  __proto__: null,
  case: 'Cases',
  constructor: 'Constructors',
  'static property': 'Type properties',
  property: 'Properties',
  constant: 'Constants',
  'static function': 'Type methods',
  function: 'Functions',
  subscript: 'Subscripts',
  operator: 'Operators',
}
const own = {
  web: { __proto__: null, function: 'Methods' },
  apple: { __proto__: null, function: 'Methods', constructor: 'Initializers' },
  android: { __proto__: null, case: 'Entries' },
  // Beside the types, everywhere the same.
  none: { __proto__: null },
}
const singular = {
  class: 'Class',
  struct: 'Structure',
  interface: 'Interface',
  protocol: 'Protocol',
  enum: 'Enumeration',
  object: 'Object',
  annotation: 'Annotation',
  type: 'Type',
  typealias: 'Type alias',
  function: 'Function',
  property: 'Property',
  constant: 'Constant',
}

/** What the grammar has to see before a member, so that it knows what it reads. */
const around = {
  web: () => 'interface X {',
  apple: (kind) => (kind === 'case' ? 'enum X {' : 'class X {'),
  android: (kind) => (kind === 'case' ? 'enum class X {' : 'class X {'),
}

const tidy = (text) => text.replace(/[^\w.$]+/g, '-').replace(/^-+|-+$/g, '')

/** Everything about one version: its symbols, and the page and the place of each. */
export function read(sdk, version) {
  const { symbols } = JSON.parse(readFileSync(new URL(`${sdk}/${version}.json`, folder)))
  const base = `docs/${sdk}/reference/${version}`
  const byId = new Map(symbols.map((symbol) => [symbol.id, symbol]))
  const pages = new Map()
  const title = (symbol) =>
    (byId.has(symbol.parent) ? title(byId.get(symbol.parent)) + '.' : '') + symbol.name
  const alone = symbols.filter((symbol) => !symbol.parent || types[symbol.kind])
  // Types first: where a function has the same name but for a capital letter, it is the one that moves.
  for (const symbol of [
    ...alone.filter(({ kind }) => types[kind]),
    ...alone.filter(({ kind }) => !types[kind]),
  ]) {
    const name = title(symbol)
    let key = tidy(name)
    const taken = [...pages.values()].find((page) => page.key.toLowerCase() === key.toLowerCase())
    if (taken?.title === name && taken.module === symbol.module && !types[taken.kind]) {
      taken.symbols.push(symbol)
      symbol.page = taken
      continue
    }
    if (taken) key += '-' + tidy(symbol.kind)
    if (pages.has(key)) throw new Error(`${sdk} ${version}: two pages are called ${key}`)
    symbol.page = {
      key,
      title: name,
      kind: symbol.kind,
      module: symbol.module,
      symbols: [symbol],
      members: [],
      nested: [],
    }
    pages.set(key, symbol.page)
  }
  for (const symbol of symbols) {
    const parent = byId.get(symbol.parent)
    if (parent) parent.page[types[symbol.kind] ? 'nested' : 'members'].push(symbol)
  }
  // The place of a member or of an overload on its page.
  for (const page of pages.values()) {
    const taken = new Set(['main', 'top', 'site-menu', 'parts', 'about'])
    for (const symbol of [...page.symbols.slice(1), ...page.members]) {
      const name = tidy(symbol.name) || symbol.kind
      let place = name
      for (let at = 2; taken.has(place); at++) place = `${name}-${at}`
      taken.add(place)
      symbol.page = page
      symbol.place = place
    }
  }
  const href = (symbol) => `/${base}/${symbol.page.key}/` + (symbol.place ? '#' + symbol.place : '')
  return { sdk, version, base, symbols, pages, href, byId }
}

/** Links between symbols become addresses. */
const linked = (book, text) =>
  text.replace(/\]\(ref:([^\s()]*(?:\([^\s()]*\)[^\s()]*)*)\)/g, (_, id) => `](${href(book, id)})`)
const href = (book, id) => {
  const symbol = book.byId.get(id)
  if (!symbol) throw new Error(`${book.sdk} ${book.version}: a link to ${id}, which is not there`)
  return encodeURI(book.href(symbol))
}

const prose = (book, text) =>
  markdown(
    linked(book, text).replace(/^```(\w*)$/gm, (_, language) => '```' + language),
    { blocks: samples(book.sdk) },
  ).html
const sentence = (book, text) => inline(linked(book, text).replace(/\s*\n\s*/g, ' '))

/** Code in a comment names its language, or it is in the language of the SDK. */
const samples = (sdk) => {
  const show = (language) => (source) =>
    `<pre class="signature sample" data-language="${language}"><code>${colored(pieces(language, source))}</code></pre>`
  return {
    '': show(languages[sdk]),
    ts: show('typescript'),
    html: show('html'),
    js: show('javascript'),
    swift: show('swift'),
    kotlin: show('kotlin'),
  }
}

/** The first sentence, without links, for lists and search. */
export const brief = (symbol) => {
  const text = (symbol.text ?? '')
    .split(/\n\s*\n|\n(?=[-*] |```)/)[0]
    .replace(/\[((?:[^\]\\]|\\.)*)\]\([^\s()]*(?:\([^\s()]*\)[^\s()]*)*\)/g, '$1')
    .replace(/\s+/g, ' ')
  return /^.*?[.!?:](?=\s+[A-Z`]|$)/.exec(text)?.[0] ?? text
}

/** A long declaration gets a line for each parameter. */
function wrapped(letters) {
  const text = letters.map(([letter]) => letter).join('')
  const start = text.lastIndexOf('\n', text.search(/\(|$/)) + 1
  if (text.slice(start).includes('\n') || text.length - start <= 72) return letters
  // The parentheses of a function or a constructor, not those of an annotation.
  const open =
    text.startsWith('@') && start === 0
      ? text.search(/(?<=\w|[?>`])\((?![^)]*\)\s*@)/)
      : text.indexOf('(', start)
  if (open < 0) return letters
  const cuts = []
  let depth = 0
  let end = -1
  for (let at = open; at < text.length; at++) {
    if ('([{<'.includes(text[at])) depth++
    // The arrow of a function type closes nothing.
    else if (')]}'.includes(text[at]) || (text[at] === '>' && !'-='.includes(text[at - 1]))) depth--
    if (depth === 1 && text[at] === ',') cuts.push(at)
    if (depth === 0) {
      end = at
      break
    }
  }
  if (end < 0 || end === open + 1) return letters
  const skip = new Set(cuts.map((at) => at + 1).filter((at) => text[at] === ' '))
  return letters.flatMap((letter, at) => {
    if (skip.has(at)) return []
    if (at === open || cuts.includes(at)) return [letter, ['\n'], [' '], [' ']]
    if (at === end) return [['\n'], letter]
    return [letter]
  })
}

/** The declaration in color, where each type of the SDK leads to its page. */
function signature(book, symbol) {
  const letters = wrapped(
    symbol.declaration.flatMap(([text, id]) => [...text].map((letter) => [letter, id])),
  )
  const source = letters.map(([letter]) => letter).join('')
  const before = symbol.parent ? around[book.sdk](symbol.kind) : ''
  const names = pieces(languages[book.sdk], source, before).flatMap(({ text, name }) =>
    [...text].map(() => name),
  )
  let html = ''
  for (let at = 0; at < letters.length;) {
    const [, id] = letters[at]
    let end = at
    while (end < letters.length && letters[end][1] === id) end++
    const runs = []
    for (let i = at; i < end; i++)
      if (runs.length && runs.at(-1).name === names[i]) runs.at(-1).text += letters[i][0]
      else runs.push({ text: letters[i][0], name: names[i] })
    // The compiler knows better than a grammar what is a type.
    html += id ? `<a href="${href(book, id)}">${colored(runs)}</a>` : colored(runs)
    at = end
  }
  return `<pre class="signature" data-language="${languages[book.sdk]}"><code>${html}</code></pre>`
}

const fields = (book, symbol) => {
  const rows = [
    ...(symbol.params ?? []).map(({ name, text }) => [`<code>${escape(name)}</code>`, text]),
    ...(symbol.returns ? [['Returns', symbol.returns]] : []),
    ...(symbol.throws ?? []).map(({ name, text }) => [
      name ? `Throws <code>${escape(name)}</code>` : 'Throws',
      text,
    ]),
  ]
  return rows.length
    ? `<dl class="facts fields">${rows.map(([name, text]) => `<div><dt>${name}</dt><dd>${sentence(book, text)}</dd></div>`).join('')}</dl>`
    : ''
}

const about = (book, symbol) =>
  [
    symbol.platforms ? `<p class="only">Only on ${symbol.platforms.join(' and ')}</p>` : '',
    symbol.deprecated
      ? `<p class="only"><strong>Deprecated.</strong> ${sentence(book, symbol.deprecated)}</p>`
      : '',
    symbol.text ? `<div class="prose">${prose(book, symbol.text)}</div>` : '',
    fields(book, symbol),
  ].join('')

/** Groups in the order of the names above. */
function grouped(book, list, order) {
  const heading = (symbol) =>
    symbol.extends
      ? `${symbol.extends} modifiers`
      : (own[book.sdk][symbol.kind] ?? order[symbol.kind])
  const kinds = Object.keys(order)
  const sorted = list.toSorted((a, b) => kinds.indexOf(a.kind) - kinds.indexOf(b.kind))
  return Map.groupBy(sorted, heading)
}

/** Lists in the contents and on the first page: types, then what stands beside them. */
const order = { __proto__: null, ...types, ...members }
const tops = (book) =>
  [...book.pages.values()]
    .filter((page) => !page.symbols[0].parent)
    .map((page) => page.symbols[0])
    .toSorted((a, b) => a.name.localeCompare(b.name, 'en'))
const topGroups = (book, list) => {
  const groups = grouped({ ...book, sdk: 'none' }, list, order)
  return [...groups]
}
const rows = (book, list) =>
  `<ul class="symbols">${list
    .map(
      (symbol) =>
        `<li><a href="${href(book, symbol.id)}"><code>${escape(symbol.page.title)}</code></a>${symbol.text ? `<p>${inline(brief(symbol))}</p>` : ''}</li>`,
    )
    .join('')}</ul>`

/** The same page in another version, or the first page of that version. */
const otherVersions = (book, all, key) =>
  all.length < 2
    ? `<p class="version">Version ${book.version}</p>`
    : `<details class="version"><summary>Version ${book.version}</summary><ul>${all
        .map((other) => {
          const at = `/${other.base}/` + (key && other.pages.has(key) ? key + '/' : '')
          return `<li><a href="${at}"${other === book ? ' aria-current="true"' : ''}>${other.version}${other === all[0] ? ' (newest)' : ''}</a></li>`
        })
        .join('')}</ul></details>`

const names = { web: 'Web', apple: 'Apple', android: 'Android' }

/** Every type and function of the SDK, with the page that is open marked. */
const contents = (book, all, key) => {
  const top = key && key.split('.')[0]
  return `<nav class="contents" aria-label="Reference">
      <div class="sdk-switch">${Object.keys(names)
        .map((id) => {
          const [newest] = versions(id)
          return `<a href="/docs/${id}/reference/${id === book.sdk ? book.version : newest}/"${id === book.sdk ? ' aria-current="true"' : ''}>${names[id]}<span class="visually-hidden"> SDK</span></a>`
        })
        .join('')}</div>
      ${otherVersions(book, all, key)}
      <a class="go" href="/docs/${book.sdk}/">Guide</a>
      ${topGroups(book, tops(book))
        .map(
          ([name, list]) =>
            `<p class="part">${name}</p><ul>${list
              .map(
                (symbol) =>
                  `<li><a href="${href(book, symbol.id)}"${symbol.page.key === key ? ' aria-current="page"' : symbol.page.key === top ? ' aria-current="true"' : ''}>${escape(symbol.name)}</a></li>`,
              )
              .join('')}</ul>`,
        )
        .join('')}
    </nav>`
}

const search = (book) =>
  `<form class="filters find" role="search" hidden data-index="/${book.base}/symbols.json"><input class="field" type="search" placeholder="Search ${names[book.sdk]} SDK ${book.version}" aria-label="Search the reference" autocomplete="off" spellcheck="false"></form><div class="found" role="status" hidden></div>`

const frame = (book, all, key, { trail, title, intro, body }) => `<div class="wrap">
  <div class="page-top">
    ${trail}
    <h1>${title}</h1>
    <p>${intro}</p>
    ${asMarkdown}
  </div>
</div>
<details class="contents-fold"><summary class="wrap"><span>Contents</span><span class="now">${names[book.sdk]} SDK ${book.version}</span></summary><div class="wrap">${contents(book, all, key)}</div></details>
<div class="guide wrap">
  <aside>${contents(book, all, key)}</aside>
  <div class="entry">
    ${search(book)}
    ${
      book === all[0]
        ? ''
        : `<p class="only older">This is version ${book.version}. <a href="/${all[0].base}/${key && all[0].pages.has(key) ? key + '/' : ''}">Go to ${all[0].version}, the newest</a></p>`
    }
    ${body}
  </div>
</div>`

// Whoever names a type in an answer or a bug report wants one address, whatever the version.
const shared = (book, all) => ({
  styles: ['/pages/docs.css', '/pages/reference.css'],
  scripts: ['/reference.js'],
  className: 'docs-guide docs-reference',
  social: `docs/${book.sdk}`,
  indexed: book === all[0],
})

const imports = (book, page) => {
  const [symbol] = page.symbols
  // A type inside another comes with it.
  const [name] = page.title.split('.')
  const line =
    book.sdk === 'web'
      ? `import { ${name} } from '${symbol.module}'`
      : `import ${symbol.package}.${name}`
  return `<code class="signature-line">${colored(pieces(languages[book.sdk], line))}</code>`
}

function symbolPage(book, all, page) {
  const [first, ...overloads] = page.symbols
  const parent = book.byId.get(first.parent)
  const kind = first.extends ? `${first.extends} modifier` : singular[first.kind]
  const facts = [
    ...(book.sdk === 'apple' ? [] : [['Import', imports(book, page)]]),
    ...(book.sdk === 'android' ? [['Artifact', `<code>${first.module}</code>`]] : []),
    ...(book.sdk === 'apple'
      ? [['Platforms', first.platforms ? first.platforms.join(' and ') : 'macOS, iOS and tvOS']]
      : []),
    ...(first.conforms
      ? [['Conforms to', first.conforms.map((name) => `<code>${name}</code>`).join(', ')]]
      : []),
  ]
  const parts = [...grouped(book, page.members, members)]
  const nested = page.nested.length
    ? `<section aria-labelledby="parts"><h2 id="parts">Types</h2>${rows(book, page.nested)}</section>`
    : ''
  return {
    ...shared(book, all),
    title: `${page.title} · ${names[book.sdk]} SDK ${book.version}`,
    breadcrumb: page.title,
    description:
      plain(brief(first)) || `${kind} of the XVP ${names[book.sdk]} SDK ${book.version}.`,
    body: frame(book, all, page.key, {
      trail: parent
        ? `<a class="trail" href="${href(book, parent.id)}">${escape(parent.page.title)}</a>`
        : `<a class="trail" href="/${book.base}/">${names[book.sdk]} SDK ${book.version}</a>`,
      title: escape(page.title).replace(/(?<=[a-z])(?=[A-Z])|(?<=\.)/g, '<wbr>'),
      intro: kind,
      body: `<section class="symbol">${signature(book, first)}${about(book, first)}
      ${facts.length ? `<dl class="facts">${facts.map(([name, text]) => `<div><dt>${name}</dt><dd>${text}</dd></div>`).join('')}</dl>` : ''}</section>
    ${overloads.map((symbol) => `<section class="symbol" id="${symbol.place}">${signature(book, symbol)}${about(book, symbol)}</section>`).join('')}
    ${nested}
    ${parts
      .map(
        ([
          name,
          list,
        ]) => `<section aria-labelledby="${tidy(name)}-title"><h2 id="${tidy(name)}-title">${name}</h2>
      ${list
        .map(
          (symbol) =>
            `<section class="symbol" id="${symbol.place}"><h3><a href="#${symbol.place}">${escape(symbol.name)}</a></h3>${signature(book, symbol)}${about(book, symbol)}</section>`,
        )
        .join('\n      ')}</section>`,
      )
      .join('\n    ')}`,
    }),
  }
}

const plain = (text) => text.replace(/[`*]/g, '')

function firstPage(book, all) {
  const modules = Map.groupBy(tops(book), ({ module }) => module)
  const { name, language } = latest.sdks[book.sdk]
  return {
    ...shared(book, all),
    title: `${name} ${book.version} reference`,
    breadcrumb: `Reference ${book.version}`,
    description: `Every public type, function and property of the XVP ${name} ${book.version} for ${language}.`,
    body: frame(book, all, '', {
      trail: `<a class="trail" href="/docs/${book.sdk}/">${name}</a>`,
      title: `${name} reference`,
      intro: `Version ${book.version}, with all ${number(book.symbols.length)} public names.`,
      body: [...modules]
        .map(
          ([module, list]) =>
            `<section aria-labelledby="${tidy(module)}-title"><h2 id="${tidy(module)}-title"><code>${module}</code></h2>${topGroups(
              book,
              list,
            )
              .map(([heading, some]) => `<h3>${heading}</h3>${rows(book, some)}`)
              .join('')}</section>`,
        )
        .join('\n    '),
    }),
  }
}

/** All pages of an SDK by address. */
export function reference(sdk) {
  const all = versions(sdk).map((version) => read(sdk, version))
  return Object.fromEntries(
    all.flatMap((book) => [
      [book.base, firstPage(book, all)],
      ...[...book.pages.values()].map((page) => [
        `${book.base}/${page.key}`,
        symbolPage(book, all, page),
      ]),
    ]),
  )
}

/** What the search field reads: the name, the address and the first sentence of each symbol. */
export function searchFiles() {
  return Object.keys(languages).flatMap((sdk) =>
    versions(sdk).map((version) => {
      const book = read(sdk, version)
      const list = book.symbols.map((symbol) => [
        symbol.place && symbol.parent ? `${symbol.page.title}.${symbol.name}` : symbol.page.title,
        book.href(symbol).slice(book.base.length + 2),
        plain(brief(symbol)),
      ])
      return [`${book.base}/symbols.json`, JSON.stringify(list)]
    }),
  )
}

/** Addresses without a version lead to the newest one. */
export const newest = () =>
  Object.keys(languages)
    .filter((sdk) => versions(sdk).length)
    .flatMap((sdk) => {
      const to = `/docs/${sdk}/reference/${versions(sdk)[0]}`
      return [
        `/docs/${sdk}/reference ${to}/ 302`,
        `/docs/${sdk}/reference/ ${to}/ 302`,
        `/docs/${sdk}/reference/latest/* ${to}/:splat 302`,
      ]
    })

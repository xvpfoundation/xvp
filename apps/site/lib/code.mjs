// Code samples, colored at build time by the grammars that VS Code uses, one for each language.
import { createHighlighter } from 'shiki'
import { escape } from './ui.mjs'

const theme = 'github-light' // Only for reading the grammar. The colors are in styles/components.css.
const languages = {
  swift: 'swift',
  kt: 'kotlin',
  kts: 'kotlin',
  kotlin: 'kotlin',
  rust: 'rust',
  ts: 'typescript',
  typescript: 'typescript',
  js: 'javascript',
  javascript: 'javascript',
  html: 'html',
  css: 'css',
  xml: 'xml',
  toml: 'toml',
  terminal: 'shellscript',
  prompt: 'text',
}
const highlighter = await createHighlighter({
  langs: [...new Set(Object.values(languages))],
  themes: [theme],
})

/** The language that a label such as "Movie.swift" or "Terminal, after a build" names. */
function languageOf(label) {
  const word = /\.(\w+)(?=[,\s]|$)/.exec(label)?.[1] ?? /^\w+/.exec(label)?.[0] ?? ''
  const language = languages[word.toLowerCase()]
  if (!language) throw new Error(`Which language is the sample "${label}" in? Name it.`)
  return language
}

const kinds = [
  ['c', /^comment/],
  ['s', /^string\.(?!unquoted)/],
  ['n', /^constant\.(numeric|language|other\.color)|^keyword\.other\.unit|^support\.constant/],
  [
    'k',
    /^(punctuation\.definition|storage\.(modifier|type))\.(attribute|annotation)|^entity\.name\.type\.annotation/,
  ],
  [
    't',
    /^variable\.language\.generic-parameter|^entity\.other\.attribute-name|^support\.type\.property-name|^entity\.name\.type|^support\.(type|class)/,
  ],
  ['f', /^entity\.name\.(function|command)|^support\.function/],
  [
    'k',
    /^keyword\.(?!operator(?!\.(new|expression)))|^storage|^entity\.name\.tag|^variable\.language/,
  ],
]
// The grammars leave some types without a name, and call the initializer of one a function.
// Swift writes no constant in capitals, so there `URL` is a type, too.
const isType = (word, language) =>
  (language === 'swift' ? /^[A-Z]\w*$/ : /^[A-Z]\w*[a-z]\w*$/).test(word)
const typed = new Set(['swift', 'kotlin', 'typescript', 'javascript', 'rust'])

function kind(text, scopes, language) {
  const names = scopes.map(({ scopeName }) => scopeName).reverse()
  // Code inside a string is code again.
  const inside = names.findIndex((name) =>
    /^(meta\.(embedded|template\.expression)|source)/.test(name),
  )
  const near = inside > 0 ? names.slice(0, inside) : names
  if (near.some((name) => kinds[0][1].test(name))) return 'c'
  if (near.some((name) => kinds[1][1].test(name))) return 's'
  const found = near.map((name) => kinds.find(([, test]) => test.test(name))?.[0]).find(Boolean)
  if (!typed.has(language) || found === 'k' || found === 'n') return found
  if (isType(text.trim(), language)) return 't'
  // Types with a small letter, such as `string`, are words of the language.
  return found === 't' && ['kotlin', 'swift'].includes(language) ? undefined : found
}

/** Pieces of the source, each with its kind if it has one. `around` is what the grammar needs to see before it. */
export function pieces(language, source, around = '') {
  if (language === 'text') return [{ text: source }]
  const lines = highlighter.codeToTokensBase(around ? around + '\n' + source : source, {
    lang: language,
    theme,
    includeExplanation: 'scopeName',
  })
  const all = []
  const add = (text, name) => {
    if (all.length && (all.at(-1).name === name || !text.trim())) all.at(-1).text += text
    else all.push({ text, name })
  }
  for (const [at, line] of lines.slice(around ? around.split('\n').length : 0).entries()) {
    if (at) add('\n')
    const parts = line.flatMap(({ explanation }) => explanation)
    for (const [i, { content, scopes }] of parts.entries()) {
      // An argument label stands before a colon. It calls nothing.
      const label = language === 'swift' && /^\s*:/.test(parts[i + 1]?.content ?? '')
      const name = kind(content, scopes, language)
      // Names and the space or the signs around them come in one piece. Only the name has a color.
      const [, before, word, after] = /^(\s*)([^]*?)(\s*)$/.exec(content)
      if (before) add(before)
      if (name || !typed.has(language)) add(word, label && name === 'f' ? undefined : name)
      else for (const part of word.split(/\b/)) add(part, isType(part, language) ? 't' : undefined)
      if (after) add(after)
    }
  }
  return all
}

export const colored = (all) =>
  all
    .map(({ text, name }) => (name ? `<span class="${name}">${escape(text)}</span>` : escape(text)))
    .join('')

export const code = (label, source, language = languageOf(label)) =>
  `<div class="code"><div class="code-head" data-language="${language}"><span>${label}</span><button type="button" class="copy" hidden>Copy</button></div><pre tabindex="0" aria-label="${escape(label)}"><code>${colored(pieces(language, source))}</code></pre></div>`

// Pages as Markdown, for coding agents and for whoever wants the text alone. It reads the HTML
// that this site writes, where every tag is closed, so a page says the same in both.
import { site } from './site.mjs'

/** The pages that somebody who builds with an SDK needs. */
export const hasMarkdown = (slug) =>
  /^docs(\/|$)/.test(slug) || ['formats', 'platforms/features'].includes(slug)

const alone = new Set(['br', 'col', 'img', 'input', 'source', 'wbr'])
// The frame of a page, its controls and its drawings.
const left = new Set(['aside', 'button', 'col', 'form', 'img', 'input', 'nav', 'source', 'svg'])
const blocks = new Set(
  'article details div dl figure h1 h2 h3 h4 header ol p pre section table ul'.split(' '),
)
const signs = { amp: '&', lt: '<', gt: '>', quot: '"', nbsp: ' ', NoBreak: '' }
const decode = (text) =>
  text.replace(/&(\w+);/g, (_, name) => {
    if (!(name in signs)) throw new Error(`Which sign is &${name};?`)
    return signs[name]
  })

function read(html) {
  const root = { tag: 'main', attributes: {}, children: [] }
  const open = [root]
  for (const [, text, end, tag, attributes] of html.matchAll(
    /([^<]+)|<(\/?)([\w-]+)((?:\s+[\w:-]+(?:="[^"]*")?)*)\s*\/?>/g,
  )) {
    if (text) open.at(-1).children.push(decode(text))
    else if (!end) {
      const node = { tag, children: [] }
      node.attributes = Object.fromEntries(
        [...attributes.matchAll(/([\w:-]+)(?:="([^"]*)")?/g)].map(([, name, value = '']) => [
          name,
          decode(value),
        ]),
      )
      open.at(-1).children.push(node)
      if (!alone.has(tag)) open.push(node)
    } else if (open.pop().tag !== tag) throw new Error(`A </${tag}> closes nothing`)
  }
  return root
}

const words = (node) => (node.children ? node.children.map(words).join('') : node)
const find = (node, tags) =>
  (node.children ?? []).flatMap((child) => (tags.includes(child.tag) ? child : find(child, tags)))
const skipped = ({ tag, attributes = {} }) =>
  left.has(tag) ||
  'hidden' in attributes ||
  attributes['aria-hidden'] === 'true' ||
  /\b(as-markdown|contents-fold|index-small|scripted|tiers|trail)\b/.test(attributes.class)

/** The body of a page as Markdown. Its links are whole, and lead to Markdown where there is some. */
export function plain(slug, html) {
  const here = `${site}/${slug}/`
  const address = (href) => {
    const url = new URL(href, here)
    if (url.origin !== site) return url.href
    if (url.pathname === new URL(here).pathname && url.hash) return url.hash
    if (!url.pathname.endsWith('/') || !hasMarkdown(url.pathname.slice(1, -1))) return url.href
    return site + url.pathname + 'index.md' + url.hash
  }

  const line = (node) => {
    if (typeof node === 'string') return node.replace(/\s+/g, ' ').replace(/[\\`*<]/g, '\\$&')
    if (skipped(node)) return ''
    if (node.tag === 'br') return ' '
    if (node.tag === 'code') {
      const text = words(node).replace(/\s+/g, ' ')
      return text.includes('`') ? `\`\` ${text} \`\`` : `\`${text}\``
    }
    if (blocks.has(node.tag)) return ` ${flat(node)} `
    const text = node.children.map(line).join('')
    if (node.tag === 'a') {
      // A row that is one link: its name leads there, and the details follow.
      const [name, ...details] = node.children
      return name.tag === 'strong' && details.length
        ? `[${line(name)}](${address(node.attributes.href)}): ${details.map(line).join(', ')}`
        : `[${text}](${address(node.attributes.href)})`
    }
    if (['b', 'strong'].includes(node.tag)) return `**${text}**`
    if (['em', 'i'].includes(node.tag)) return `*${text}*`
    if (/\b(note-card|remark)\b/.test(node.attributes.class)) return ` (${text})`
    return /\bends\b/.test(node.attributes.class) ? ` ${text}` : text
  }
  const trim = (text) => text.replace(/\s+/g, ' ').trim()
  const inside = (node) => trim(node.children.map(line).join(''))

  // The level of the heading above. In a line it is 0, and a heading there is only bold.
  let level = 1
  const at = (depth, work) => {
    const before = level
    level = depth
    const done = work()
    level = before
    return done
  }
  /** Everything in one line, for the entry of a list and the cell of a table. */
  const flat = (node) => {
    const [first = '', ...rest] = at(0, () => body(node))
    const named = rest.length && /^(\[|\*\*)/.test(first) && !/[.:]\W*$/.test(first)
    return trim(first + (named ? ': ' : ' ') + rest.join(' '))
  }

  function body(node) {
    const all = []
    let run = ''
    const rest = () => {
      if (trim(run)) all.push(trim(run))
      run = ''
    }
    for (const child of node.children) {
      if (blocks.has(child.tag)) {
        rest()
        if (!skipped(child)) all.push(...block(child))
      } else run += line(child)
    }
    rest()
    return all
  }

  function block(node) {
    const { tag, attributes } = node
    if (/^h\d$/.test(tag)) {
      // A name that leads to itself needs no link here.
      const [only] = node.children
      const text = only.attributes?.href?.startsWith('#') ? inside(only) : inside(node)
      if (!level) return [`**${text}**`]
      level = Number(tag[1])
      return ['#'.repeat(level) + ' ' + text]
    }
    if (tag === 'pre')
      return [`\`\`\`${attributes['data-language'] ?? ''}\n${words(node).trim()}\n\`\`\``]
    if (/^code\b/.test(attributes.class)) {
      const [head, pre] = node.children
      pre.attributes['data-language'] = head.attributes['data-language']
      // The place of a bare sample says what it is.
      return [...(attributes.class === 'code' ? [`**${inside(head)}**`] : []), ...block(pre)]
    }
    if (tag === 'details') {
      const [summary, ...children] = node.children
      if (!level) return [inside(summary), ...body({ children })]
      return at(level + 1, () => ['#'.repeat(level) + ' ' + inside(summary), ...body({ children })])
    }
    if (tag === 'ol' || tag === 'ul') {
      const mark = (index) => (tag === 'ol' ? index + 1 + '.' : '-')
      const items = find(node, ['li']).map((item, index) => `${mark(index)} ${flat(item)}`)
      return [items.join('\n')]
    }
    if (tag === 'dl') {
      const parts = find(node, ['dt', 'dd'])
      const row = (part) => (part.tag === 'dt' ? `- **${flat(part)}**: ` : flat(part) + '\n')
      return [parts.map(row).join('').trim()]
    }
    if (tag === 'table') {
      const [head, ...rows] = find(node, ['tr']).map((row) =>
        find(row, ['th', 'td']).map((cell) => flat(cell).replaceAll('|', '\\|')),
      )
      const lines = [head, head.map(() => '---'), ...rows]
      return [lines.map((row) => `| ${row.join(' | ')} |`).join('\n')]
    }
    return body(node)
  }

  return body(read(html)).join('\n\n')
}

/** A whole file: what the page is, where the others are, and its text. */
export const markdownPage = (slug, { title, description }, html) => `---
title: ${JSON.stringify(title)}
description: ${JSON.stringify(description)}
url: ${site}/${slug}/
---

> All documentation: ${site}/llms.txt

${plain(slug, html)}
`

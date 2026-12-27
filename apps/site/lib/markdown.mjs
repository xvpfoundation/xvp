// A small converter for the posts in content/. It knows headings, paragraphs,
// lists, quotes, tables, pictures, code, links and emphasis. HTML in a post is
// shown as text, so a post can never change the page around it.
import { code } from './code.mjs'
import { escape } from './ui.mjs'

/** Splits a file into the `key: value` lines between two `---` and the text after them. */
export function parse(file, name = 'a post') {
  const match = file.match(/^---\n([^]*?)\n---\n([^]*)$/)
  if (!match) throw new Error(`${name} has no front matter`)
  const data = {}
  for (const line of match[1].split('\n')) {
    const at = line.indexOf(':')
    if (at < 1) throw new Error(`${name}: "${line}" is not a "key: value" line`)
    const value = line.slice(at + 1).trim()
    data[line.slice(0, at).trim()] = { true: true, false: false }[value] ?? value
  }
  return { data, text: match[2] }
}

export const slug = (text) =>
  text
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '')

/** Web pages, mail and places on this site. Anything else, such as `javascript:`, fails the build. */
function address(url) {
  if (/^(https?:\/\/|mailto:|\/(?!\/)|#)/.test(url)) return escape(url)
  throw new Error(`A post links to "${url}"`)
}

const plain = (text) => text.replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/[*`]/g, '')

/** Links, code and emphasis inside a line. */
export function inline(text) {
  // Code waits outside while the rest is read, so nothing in it changes.
  const kept = []
  return escape(
    text.replace(
      /`([^`]+)`/g,
      (_, source) => `\0${kept.push(`<code>${escape(source)}</code>`) - 1}\0`,
    ),
  )
    .replace(
      /\[([^\]]+)\]\(([^)\s]+)\)/g,
      (_, label, url) => `<a href="${address(url.replaceAll('&amp;', '&'))}">${label}</a>`,
    )
    .replace(/(?<=\p{L})'(?=\p{L})/gu, '’')
    .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
    .replace(/\*([^*]+)\*/g, '<em>$1</em>')
    .replace(/\0(\d+)\0/g, (_, i) => kept[i])
}

const cells = (line) =>
  line
    .trim()
    .replace(/^\||\|$/g, '')
    .split('|')
    .map((cell) => cell.trim())

function table(lines, about) {
  const [head, marks, ...rows] = lines.map(cells)
  const ends = marks.map((mark) => mark.endsWith(':'))
  const cell = (tag) => (text, i) =>
    `<${tag}${ends[i] ? ' class="end"' : ''}>${inline(text)}</${tag}>`
  const row = ([first, ...rest]) =>
    `<tr><th scope="row">${inline(first)}</th>${rest.map((text, i) => cell('td')(text, i + 1)).join('')}</tr>`
  return `<div class="table-frame" role="region" tabindex="0" aria-label="${escape(plain(about))}"><table class="table"><thead><tr>${head
    .map((text, i) => cell('th')(text, i).replace('<th', '<th scope="col"'))
    .join('')}</tr></thead><tbody>${rows.map(row).join('')}</tbody></table></div>`
}

/**
 * Turns Markdown into HTML. `blocks` adds kinds of fenced code: a function for
 * each name, which gets the text between the fences and returns HTML.
 */
export function markdown(text, { blocks = {} } = {}) {
  const lines = text.split('\n')
  const html = []
  const outline = []
  let about = 'Table'
  let at = 0
  const take = (test) => {
    const taken = []
    while (at < lines.length && test(lines[at])) taken.push(lines[at++])
    return taken
  }
  while (at < lines.length) {
    const line = lines[at]
    const fence = line.match(/^```\s*(.*)$/)
    const heading = line.match(/^(#{2,4}) (.+)$/)
    const picture = line.match(/^!\[([^\]]*)\]\(([^)\s]+)\)$/)
    if (!line.trim()) at++
    else if (fence) {
      at++
      const body = take((one) => !one.startsWith('```')).join('\n')
      if (at === lines.length) throw new Error('A post has code without an end')
      at++
      html.push(Object.hasOwn(blocks, fence[1]) ? blocks[fence[1]](body) : code(fence[1], body))
    } else if (heading) {
      const level = heading[1].length
      const id = slug(plain(heading[2]))
      if (outline.some((one) => one.id === id)) throw new Error(`Two headings are called "${id}"`)
      about = heading[2]
      outline.push({ id, level, text: plain(heading[2]) })
      html.push(`<h${level} id="${id}">${inline(heading[2])}</h${level}>`)
      at++
    } else if (picture) {
      html.push(
        `<figure><img draggable="false" src="${address(picture[2])}" alt="${escape(picture[1])}" loading="lazy" decoding="async"></figure>`,
      )
      at++
    } else if (/^(---|\*\*\*)$/.test(line)) {
      html.push('<hr>')
      at++
    } else if (line.startsWith('>')) {
      const quoted = take((one) => one.startsWith('>')).map((one) => one.replace(/^> ?/, ''))
      html.push(`<blockquote>${markdown(quoted.join('\n')).html}</blockquote>`)
    } else if (line.startsWith('|') && /^\|?[\s:|-]+$/.test(lines[at + 1] ?? '')) {
      html.push(
        table(
          take((one) => one.startsWith('|')),
          about,
        ),
      )
    } else if (/^([-*]|\d+\.) /.test(line)) {
      const tag = /^\d/.test(line) ? 'ol' : 'ul'
      const mark = tag === 'ol' ? /^\d+\. / : /^[-*] /
      const items = []
      // An indented line goes on with the item above it.
      for (const one of take((next) => mark.test(next) || /^ +\S/.test(next)))
        if (mark.test(one)) items.push(one.replace(mark, ''))
        else items[items.length - 1] += ' ' + one.trim()
      html.push(`<${tag}>${items.map((item) => `<li>${inline(item)}</li>`).join('')}</${tag}>`)
    } else {
      const words = take((one) => one.trim() && !/^(#{2,4} |```|>|\||!\[|[-*] |\d+\. )/.test(one))
      // A line that starts like something else but is not: keep its text.
      if (!words.length) words.push(lines[at++])
      html.push(`<p>${inline(words.join(' '))}</p>`)
    }
  }
  return { html: html.join('\n'), outline }
}

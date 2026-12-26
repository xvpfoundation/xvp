// News: one page for each Markdown file in content/news, an index and a feed.
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { markdown, parse } from '../lib/markdown.mjs'
import { bars, escape } from '../lib/ui.mjs'
import { every as articles } from './articles.mjs'

const site = 'https://xvpfoundation.com'
const folder = new URL('../content/news/', import.meta.url)
const styles = ['/pages/news.css']

const rows = (text) =>
  text
    .trim()
    .split('\n')
    .map((line) => line.split('|').map((cell) => cell.trim()))
/** A row that starts with "ours" is XVP's own and wears the accent. */
const row = ([name, ...rest]) => ({
  name: escape(name.replace(/^ours /, '')),
  ours: name.startsWith('ours '),
  rest,
})
const value = (text) => Number.parseFloat(text.replaceAll(',', ''))

// Charts that a post can use, as fenced code with one of these names.
const blocks = {
  // The result, its value and what it measures. Then a bar for each player.
  result(text) {
    const [[title, best, about], ...players] = rows(text)
    return `<figure class="result"><figcaption><span>${escape(title)}</span><strong>${escape(best)}</strong><span>${escape(about)}</span></figcaption>${bars(
      players.map(row).map(({ name, ours, rest: [shown] }) => ({
        name,
        ours,
        text: escape(shown),
        value: value(shown),
      })),
    )}</figure>`
  },
  // A name, how many, and out of how many.
  dots: (text) =>
    `<div class="tally">${rows(text)
      .map(row)
      .map(
        ({ name, ours, rest: [count, all] }) =>
          `<p class="marks${ours ? ' ours' : ''}"><span>${name}</span><span class="dots" aria-hidden="true">${Array.from({ length: all }, (_, i) => `<i${i < count ? ' class="on"' : ''}></i>`).join('')}</span><b>${count}<span class="visually-hidden"> of ${all}</span></b></p>`,
      )
      .join('')}</div>`,
  // A number and what it counts.
  stats: (text) =>
    `<dl class="stats">${rows(text)
      .map(([number, name]) => `<div><dt>${escape(name)}</dt><dd>${escape(number)}</dd></div>`)
      .join('')}</dl>`,
}

const posts = readdirSync(folder)
  .filter((name) => name.endsWith('.md'))
  .map((name) => {
    const { data, text } = parse(readFileSync(new URL(name, folder), 'utf8'), name)
    for (const key of ['title', 'date', 'summary', 'author'])
      if (!data[key]) throw new Error(`content/news/${name} has no ${key}`)
    if (Number.isNaN(Date.parse(data.date)))
      throw new Error(`content/news/${name} has no readable date`)
    const path = `news/${name.slice(0, -3)}`
    return { ...data, path, url: `/${path}/`, ...markdown(text, { blocks }) }
  })
  .toSorted((a, b) => Date.parse(b.date) - Date.parse(a.date))

const drafts = posts.filter(({ draft }) => draft)
if (drafts.length)
  console.warn(
    `${drafts.length} news posts are drafts that the owner has not approved:\n  ${drafts.map(({ path }) => `content/${path}.md`).join('\n  ')}`,
  )

// The day as it was where the post was written, wherever the site is built.
const day = (date) =>
  new Intl.DateTimeFormat('en-US', { dateStyle: 'long', timeZone: 'UTC' }).format(
    new Date(date.slice(0, 10)),
  )
const time = (date) => `<time datetime="${date}">${day(date)}</time>`

const list = (all) =>
  `<ul class="rows posts">${all
    .map(
      ({ title, summary, date, url }) =>
        `<li><a href="${url}"><strong>${escape(title)}</strong><span>${escape(summary)}${time(date)}</span></a></li>`,
    )
    .join('')}</ul>`

/** Atom, with the whole text of each post, so that a feed reader needs nothing else. */
const feed = () => `<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xml:lang="en">
<title>XVP News</title>
<subtitle>Releases of XVP, and how the work behind them was done.</subtitle>
<id>${site}/news/</id>
<link href="${site}/news/"/>
<link rel="self" type="application/atom+xml" href="${site}/news/feed.xml"/>
<icon>${site}/guide/svg/favicon.svg</icon>
<updated>${posts[0].date}</updated>
${posts
  .map(
    ({ title, summary, author, date, updated = date, url, html }) => `<entry>
<title>${escape(title)}</title>
<id>${site}${url}</id>
<link href="${site}${url}"/>
<published>${date}</published>
<updated>${updated}</updated>
<author><name>${escape(author)}</name></author>
<summary>${escape(summary)}</summary>
<content type="html">${escape(html.replace(/(href|src)="\//g, `$1="${site}/`).replace(/<button[^]*?<\/button>/g, ''))}</content>
</entry>`,
  )
  .join('\n')}
</feed>
`

const [latest, ...earlier] = posts
const index = {
  title: 'News',
  description:
    'Releases of XVP, and how the work behind them was done: the engine, the decoders and the tests.',
  styles,
  body({ out }) {
    mkdirSync(`${out}/news`, { recursive: true })
    writeFileSync(`${out}/news/feed.xml`, feed())
    return `<div class="page-top wrap">
  <h1>News</h1>
  <p>Releases of XVP, and how the work behind them was done.</p>
</div>
<article class="wrap latest">
  <div>
    ${time(latest.date)}
    <h2><a href="${latest.url}">${escape(latest.title)}</a></h2>
    <p class="lead">${escape(latest.summary)}</p>
  </div>
</article>
<section class="wrap chapter" aria-labelledby="articles-title">
  <h2 id="articles-title">Articles</h2>
  ${list(articles.map((one) => ({ ...one, url: `/${one.path}/` })))}
  <p class="follow"><a class="go" href="/articles/">See all articles</a></p>
</section>
<section class="wrap chapter" aria-labelledby="earlier-title">
  <h2 id="earlier-title">Earlier news</h2>
  ${list(earlier)}
  <p class="follow">Use a feed reader? <a href="/news/feed.xml">Follow the news there</a>.</p>
</section>`
  },
}

/** The parts of a post beside its text. A short post has none. */
function contents(post) {
  const parts = post.outline
    .filter(({ level }) => level === 2)
    .map(({ id, text }) => `<li><a href="#${id}">${escape(text)}</a></li>`)
    .join('')
  return (
    parts &&
    `<nav class="index" aria-label="In this post"><ol>${parts}</ol></nav>
  <details class="index-small"><summary>In this post</summary><ol>${parts}</ol></details>`
  )
}

const page = (post) => ({
  title: post.title,
  description: post.summary,
  styles,
  scripts: [],
  body: `<article>
<div class="page-top wrap">
  <div class="trail"><a href="/news/">News</a></div>
  <h1>${escape(post.title)}</h1>
  <p>${escape(post.summary)}</p>
</div>
<div class="wrap indexed long-read">
  ${contents(post)}
  <div class="prose">
    <p class="byline">${escape(post.author)}, ${time(post.date)}</p>
${post.html}
  </div>
</div>
</article>
<section class="wrap chapter" aria-labelledby="more-title">
  <h2 id="more-title">More news</h2>
  ${list(posts.filter((one) => one !== post).slice(0, 3))}
</section>`,
})

export default { news: index, ...Object.fromEntries(posts.map((post) => [post.path, page(post)])) }

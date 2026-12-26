// Articles: long reads. The first is interactive and comes from article.mjs.
// Every other one is a Markdown file in content/articles.
import { readFileSync, readdirSync } from 'node:fs'
import { buildArticle, chapters, terms } from '../article.mjs'
import { markdown, parse } from '../lib/markdown.mjs'
import { escape, more, number } from '../lib/ui.mjs'
import { frames as row, screen } from '../lib/visuals.mjs'

const folder = new URL('../content/articles/', import.meta.url)
const guide = 'articles/how-video-works'

const day = (date) =>
  new Intl.DateTimeFormat('en-US', { dateStyle: 'long', timeZone: 'UTC' }).format(new Date(date))
const published = (date) => `<time datetime="${date}">${day(date)}</time>`
const byline = ({ author, date }) => `<p class="byline">${escape(author)}, ${published(date)}</p>`
const seconds = (time) => (time / 1000).toFixed(1) + ' s'
const middle = (values) => {
  const sorted = values.toSorted((a, b) => a - b)
  const half = sorted.length >> 1
  return sorted.length % 2 ? sorted[half] : (sorted[half - 1] + sorted[half]) / 2
}

/** A list cannot be a picture for a screen reader, so the picture goes around it. */
const frames = (...what) =>
  row(...what).replace(
    /^<ol class="frames" (role="img" [^>]*)>([^]*)$/,
    '<div $1><ol class="frames" aria-hidden="true">$2</div>',
  )

/** One bar for each session of the storm. The report is a copy of lab/web/storm.mjs's own. */
function storm() {
  const browsers = JSON.parse(readFileSync(new URL('storm.json', folder), 'utf8'))
  const all = browsers.flatMap(({ sessions }) => sessions)
  const most = 10_000
  if (all.some(({ waited }) => waited > most))
    throw new Error('A session waited longer than the chart shows')
  const never = all.filter(({ waited }) => !waited).length
  const missing = all.filter((one) => one.missing).length
  const longest = Math.max(...all.map(({ waited }) => waited))
  const usual = (some) => middle(all.filter(some).map(({ waited }) => waited))
  // The text beside the figure says these things.
  if (
    missing !== 31 ||
    usual(() => true) >= 1000 ||
    usual((one) => one.missing) > usual((one) => !one.missing)
  )
    throw new Error('The storm no longer matches the text of the article')
  const bar = ({ waited, missing: lost }) =>
    `<i${lost ? ' class="missing"' : ''} style="--time:${(waited / most).toFixed(4)}" title="${waited ? 'Waited ' + seconds(waited) : 'Never waited'}${lost ? '. Two seconds of the video were lost or broken' : ''}"></i>`
  const columns = browsers
    .map(
      ({ browser, version, sessions }) =>
        `<div style="--count:${sessions.length}"><p><b>${browser} ${version.replace(/\.0(\..*)?$/, '')}</b> ${sessions.length} sessions</p><div class="waits" aria-hidden="true">${sessions
          .toSorted((a, b) => b.waited - a.waited)
          .map(bar)
          .join('')}</div></div>`,
    )
    .join('')
  const rows = browsers
    .map(({ browser, version, sessions, pictures }) => {
      const times = sessions.map(({ waited }) => waited)
      return `<tr><th scope="row">${browser} ${version}</th>${[
        sessions.length,
        number(pictures),
        times.filter((time) => !time).length,
        seconds(middle(times)),
        seconds(Math.max(...times)),
      ]
        .map((value) => `<td>${value}</td>`)
        .join('')}</tr>`
    })
    .join('')
  const heads = [
    'Browser engine',
    'Sessions',
    'Pictures read',
    'Never waited',
    'Median wait',
    'Longest wait',
  ]
  return `<figure class="storm">
<figcaption><h3>How long each session waited</h3>
<p>One bar is one session of the storm, with all its waiting added up. ${never} of ${all.length} never waited, and the longest waited ${seconds(longest)}.</p>
<ul class="legend"><li>Whole video or live show</li><li class="missing">Video with two seconds lost or broken on every server</li></ul></figcaption>
<div class="engines">${columns}</div>
${more(
  'The numbers',
  `<div class="table-frame" tabindex="0" role="region" aria-label="The storm in three browser engines"><table class="table"><thead><tr>${heads.map((head) => `<th scope="col">${head}</th>`).join('')}</tr></thead><tbody>${rows}</tbody></table></div>
<p>A session has twelve seconds of storm and then calm weather, in which a video plays its last five seconds. The report counts all the time in which the player says that it waits. Recorded on a Mac on December 23, 2026.</p>`,
  { wide: true },
)}
</figure>`
}

// Figures that an article can use, as fenced code with one of these names.
const blocks = {
  storm,
  // The first number, how many, how many in a second, and the time of the first. Then the caption.
  frames(text) {
    const [numbers, caption] = text.trim().split('\n')
    return `<figure>${frames(...numbers.split(' ').map(Number))}<figcaption>${escape(caption)}</figcaption></figure>`
  },
}

const articles = readdirSync(folder)
  .filter((name) => name.endsWith('.md'))
  .map((name) => {
    const { data, text } = parse(readFileSync(new URL(name, folder), 'utf8'), name)
    for (const key of ['title', 'date', 'summary', 'author'])
      if (!data[key]) throw new Error(`content/articles/${name} has no ${key}`)
    const path = `articles/${name.slice(0, -3)}`
    const minutes = Math.round(text.replace(/```[^]*?```/g, '').split(/\s+/).length / 230)
    return { ...data, path, minutes, ...markdown(text, { blocks }) }
  })
  .toSorted((a, b) => Date.parse(b.date) - Date.parse(a.date))

const drafts = articles.filter(({ draft }) => draft)
if (drafts.length)
  console.warn(
    `Articles that the owner has not approved:\n  ${drafts.map(({ path }) => `content/${path}.md`).join('\n  ')}`,
  )

const list = (all) =>
  `<ul class="rows more-articles">${all
    .map(
      ({ path, title, summary, detail }) =>
        `<li><a href="/${path}/"><strong>${escape(title)}</strong><span>${escape(summary)}<small>${detail}</small></span></a></li>`,
    )
    .join('')}</ul>`
const detail = ({ date, minutes }) => `${published(date)} · ${minutes} minutes to read`
const first = {
  path: guide,
  title: 'How video playback works',
  date: '2026-12-21',
  author: 'XVP Foundation',
  summary: 'Step through frames, take an MP4 apart and see what keeps picture and sound together.',
}
first.detail = `${published(first.date)} · ${chapters.length} chapters`
const others = articles.map((one) => ({ ...one, detail: detail(one) }))
export const every = [first, ...others]

const page = (article) => {
  const parts = `<ol>${article.outline
    .filter(({ level }) => level === 2)
    .map(({ id, text }) => `<li><a href="#${id}">${escape(text)}</a></li>`)
    .join('')}</ol>`
  return {
    title: article.title,
    date: article.date,
    description: article.summary,
    styles: ['/pages/articles.css'],
    body: `<article>
<div class="page-top wrap">
  <div class="trail"><a href="/articles/">Articles</a></div>
  <h1>${escape(article.title)}</h1>
  <p>${escape(article.summary)}</p>
</div>
<div class="wrap indexed long-read">
  <nav class="index" aria-label="In this article">${parts}</nav>
  <details class="index-small"><summary>In this article</summary>${parts}</details>
  <div class="prose">
    ${byline(article)}
${article.html}
  </div>
</div>
</article>
<section class="wrap chapter" aria-labelledby="more-title">
  <h2 id="more-title">More articles</h2>
  ${list([first, ...others.filter(({ path }) => path !== article.path)].slice(0, 3))}
</section>`,
  }
}

export default {
  articles: {
    title: 'Articles',
    description:
      'Long reads on how video works and how we test a player, with examples that run in your browser.',
    styles: ['/pages/articles.css'],
    body: `<div class="page-top wrap">
  <h1>Articles</h1>
  <p>What happens after you press Play.</p>
</div>
<article class="wrap first-article">
  <div class="duo">
    <div>
      <h2><a href="/${guide}/">${first.title}</a></h2>
      <p class="lead">${first.summary} It ends with a glossary of ${number(terms)} terms.</p>
      <p class="byline">${published(first.date)}</p>
    </div>
    ${screen('laptop')}
  </div>
  <nav class="chapters" aria-labelledby="chapters-title"><h3 id="chapters-title">${chapters.length} chapters</h3><ol>${chapters.map(([id, name]) => `<li><a href="/${guide}/#${id}">${name}</a></li>`).join('')}</ol></nav>
</article>
${
  others.length
    ? `<section class="wrap others" aria-labelledby="more-title">
  <h2 class="visually-hidden" id="more-title">More articles</h2>
  ${list(others)}
</section>`
    : ''
}`,
  },
  [guide]: {
    title: first.title,
    date: first.date,
    description:
      'See how video players decode frames, sync audio and buffer streams, with experiments that run in your browser.',
    styles: ['/pages/reader.css', '/articles/how-video-works/experiments.css'],
    body: ({ out }) => buildArticle(`${out}/sdk`, byline(first)),
  },
  ...Object.fromEntries(articles.map((article) => [article.path, page(article)])),
}

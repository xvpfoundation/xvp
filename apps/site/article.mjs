// How video playback works: the article's frame. Its text and experiments are in
// content/articles/how-video-works.html, their styles and script in src/articles.
import { readFileSync, statSync } from 'node:fs'
import { icon } from './components.mjs'

export const chapters = [
  ['motion', 'Frames &amp; motion'],
  ['pixels', 'Pixels &amp; resolution'],
  ['compression', 'Compression'],
  ['tracks', 'Inside an MP4'],
  ['demuxing', 'Demuxing'],
  ['timing', 'Audio sync'],
  ['streaming', 'Streaming &amp; buffering'],
  ['player', 'From file to screen'],
  ['architecture', 'Inside XVP'],
  ['compare', 'Codec support'],
  ['xvp', 'Playback problems'],
  ['glossary', 'Glossary'],
]
const text = readFileSync(new URL('content/articles/how-video-works.html', import.meta.url), 'utf8')
const found = [...text.matchAll(/<section id="([^"]+)"/g)].map(([, id]) => id)
if (found.join() !== chapters.map(([id]) => id).join())
  throw new Error('The contents of How video playback works do not match its chapters')

export const terms = text.match(/id="def-/g).length

const contents = `<ol>${chapters.map(([id, name]) => `<li><a href="#${id}">${name}</a></li>`).join('')}</ol>`

/** The body of the page. `sdk` is the folder of the published Web SDK, for the sizes of its
 * source archives. */
export function buildArticle(sdk, byline) {
  const resources = [
    ['notices.txt', 'Licenses and credits'],
    ['codecs/ffmpeg-9.0.3.tar.xz', 'FFmpeg source'],
    ['codecs/dav1d-1.5.4.tar.xz', 'dav1d source'],
    ['codecs/source.tar.gz', 'Build scripts and relinking instructions'],
  ]
    .map(([file, label]) => {
      const { size } = statSync(sdk + '/' + file)
      const amount = size < 1e6 ? Math.ceil(size / 1000) + ' KB' : (size / 1e6).toFixed(1) + ' MB'
      const format = file.replace(/^.*?\.(?=(tar\.)?\w+$)/, '').toUpperCase()
      return `<a class="resource-link" href="/sdk/${file}" download>${icon('Download')}<span>${label}</span><small>${format} · ${amount}</small></a>`
    })
    .join('')
  const content = text
    .replace(/<img(?=\s)/g, '<img draggable="false"')
    .replace('<!-- download-icon -->', icon('Download'))
    .replace('<!-- codec-downloads -->', resources)
  return `<div class="reader">
<div class="page-top wrap">
  <div class="trail"><a href="/articles/">Articles</a></div>
  <h1>How video playback works</h1>
  <p>Take a video apart, frame by frame and track by track, and see what a player does to put it back together.</p>
</div>
<div class="mobile-index">
  <details class="index-small">
    <summary>Chapters<span class="section-current"></span><span class="section-count" aria-hidden="true"></span></summary>
    <nav class="section-nav" aria-label="Chapters">${contents}</nav>
  </details>
</div>
<div class="wrap indexed read">
  <nav class="index section-nav rail" aria-label="Chapters">${contents}</nav>
  <div class="indexed-body reader-content">
${byline}
${content}
  </div>
</div>
</div>`
}

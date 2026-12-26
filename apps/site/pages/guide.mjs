// The brand guide. Its content is brand/index.html, which also works without the site.
// This page puts it into the frame of the site and into the site's own parts.
import { buildGuide } from '../guide.mjs'

const chapters = [
  ['artwork', 'Artwork'],
  [
    'usage',
    'Logo usage',
    [
      ['layout', 'Size and layout'],
      ['surfaces', 'Color and imagery'],
      ['context', 'In the product'],
      ['naming', 'Name and partners'],
    ],
  ],
  [
    'platforms',
    'Platforms',
    [
      ['web', 'Web'],
      ['ios', 'iOS'],
      ['macos', 'macOS'],
      ['tvos', 'tvOS'],
      ['android', 'Android'],
      ['windows', 'Windows'],
      ['linux', 'Linux'],
    ],
  ],
  ['palette', 'Color and type'],
]
const index = (all) =>
  `<ol>${all.map(([id, name, parts]) => `<li><a href="#${id}">${name}</a>${parts ? index(parts) : ''}</li>`).join('')}</ol>`

/** Replaces a part of the guide, and stops the build if the guide no longer has it. */
function put(text, part, by) {
  const next = text.replaceAll(part, by)
  if (next === text) throw new Error(`The brand guide has no ${part}`)
  return next
}

const parts = [
  // The index beside the page takes the place of the guide's own.
  [/<nav class="(guide-index|topics|platform-jumps)"[^]*?<\/nav>/g, ''],
  // Icons and arrows: the site draws its own.
  [/<svg[^]*?<\/svg>/g, ''],
  [/\s*<span aria-hidden="true">[↑↓]<\/span\s*>/g, ''],
  [/(<h3>)<span aria-hidden="true">\d+<\/span>/g, '$1'],
  ['class="ui-button primary"', 'class="button quiet"'],
  ['class="ui-button "', 'class="button quiet"'],
  ['class="scale"', 'class="scale segments"'],
  ['class="pack"', 'class="pack go"'],
  ['class="example-link"', 'class="example-link go"'],
  ['<a href="master.svg"', '<a class="go" href="master.svg"'],
  [/<a class="back"[^]*?<\/a>/g, ''],
  // A number stays with its unit.
  [/(\d) (px|dp)\b/g, '$1&nbsp;$2'],
  // The pictures behind two of the samples.
  [
    'class="sample still"',
    'class="sample photo" style="background-image:url(/guide/examples/lantern.jpg)"',
  ],
  [
    /(class="sample playback"[^]*?)<span/g,
    '$1<span style="background-image:url(/guide/examples/night-signal.jpg)"',
  ],
  ['Color &amp; type</h2>', 'Color and type</h2>'],
  ['<ul class="access">', '<ul class="access prose">'],
  // The samples show the player, and any video would do.
  [/>(\s*)Night Signal\b/g, '>$1Sample video'],
]

export default {
  guide: {
    title: 'Brand guide',
    description:
      'Download XVP logos and app icons. How to use them, artwork for each platform, colors and type.',
    className: 'guide',
    styles: ['/pages/guide.css'],
    body: () => `<div class="page-top wrap">
  <div class="trail"><a href="/about/">Foundation</a></div>
  <h1>Brand guide</h1>
  <p>The XVP logo is a wordmark and a symbol, called Flow. Take what you need, and give it room.</p>
  <div class="actions"><a class="button quiet" href="xvp-flow.zip" download>Download all logos</a></div>
</div>
<div class="wrap indexed">
  <nav class="index guide-index" aria-label="Brand guide">${index(chapters)}</nav>
  <details class="index-small"><summary>In this guide</summary>${index(chapters.map(([id, name]) => [id, name]))}</details>
  <div class="indexed-body">
${parts.reduce((text, [part, by]) => put(text, part, by), buildGuide())}
  </div>
</div>`,
  },
}

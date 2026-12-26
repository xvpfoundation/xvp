// Run from the repository root. The master contains the only two drawing paths.
import { readFileSync } from 'node:fs'
import { execFileSync } from 'node:child_process'
import {
  group,
  ink,
  mark,
  master,
  mint,
  rect,
  save,
  svg,
  teal,
  tile,
  white,
  word,
} from './artwork.mjs'

export function png(path, artwork, width) {
  save(
    path,
    execFileSync('rsvg-convert', ['-w', String(width)], {
      input: artwork,
      maxBuffer: 8 * 1024 * 1024,
    }),
  )
}
function asset(name, art, width) {
  save(`brand/svg/${name}.svg`, art)
  png(`brand/png/${name}.png`, art, width)
}
asset('app', svg(112, 112, tile()), 1024)
asset('app-dark', svg(112, 112, tile(0, '#071714')), 1024)
asset(
  'app-tinted',
  svg(112, 112, rect(112, 112, '#161616') + group(mark('#ffffff'), 14, 21, 0.7)),
  1024,
)
asset('mark-teal', svg(120, 100, mark(teal)), 1200)
asset('favicon', svg(112, 112, tile(26)), 32)
asset('mark', svg(120, 100, mark()), 1200)
asset('lockup-on-dark', master, 1328)
asset('lockup-on-light', master.replace(mint, teal).replace(white, ink), 1328)
for (const [name, color] of [
  ['white', '#ffffff'],
  ['ink', ink],
]) {
  asset('wordmark-' + name, svg(196, 76, group(word(color), 0, 8)), 980)
  asset('mark-' + name, svg(120, 100, mark(color)), 1200)
  asset('lockup-' + name, master.replace(mint, color).replace(white, color), 1328)
}
for (const [name, symbol, type] of [
  ['dark', mint, white],
  ['light', teal, ink],
]) {
  asset(
    'stacked-on-' + name,
    svg(196, 200, group(mark(symbol), 32, 0, 1.1) + group(word(type), 0, 130)),
    980,
  )
}
// The player's pages follow the system, so their logo has both sets of colors.
save(
  'packages/xvp-web/public/xvp.svg',
  master.replace(
    '</title>\n',
    `</title>
  <style>
    @media (prefers-color-scheme: light) {
      #flow { fill: ${teal} }
      #letters { stroke: ${ink} }
    }
  </style>
`,
  ),
)
png('packages/xvp-web/public/assets/xvp-touch.png', svg(112, 112, tile()), 180)
save('brand/examples/touch.png', readFileSync('packages/xvp-web/public/assets/xvp-touch.png'))

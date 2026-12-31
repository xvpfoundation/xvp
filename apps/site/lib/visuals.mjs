// The site's own pictures. They show XVP: its screens, its engine, what it did.
// Everything is drawn from the logo or from recorded data. See DESIGN.md.
import { readFileSync } from 'node:fs'
import { icon } from '../components.mjs'
import { escape } from './ui.mjs'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')
const flow = read('../../../brand/master.svg').match(/id="flow"[^>]+ d="([^"]+)"/)[1]

/** The logo's shape as a picture. */
const art = `<svg class="art" viewBox="6 4 108 92" aria-hidden="true"><path d="${flow}"/></svg>`

const devices = {
  tv: '<i class="foot"></i>',
  laptop: '<i class="base"></i>',
  tablet: '',
  phone: '',
  pocket: '',
}
const device = (kind) =>
  `<div class="device ${kind}">${devices[kind]}<div class="glass"><div class="picture">${art}</div><div class="line"><b></b><span><i></i></span></div></div></div>`

/** The same picture on every screen at the same moment. */
export const everyScreen = () =>
  `<div class="screens-scene" role="img" aria-label="A television, a laptop, a tablet and two phones show the same picture at the same moment.">${Object.keys(devices).map(device).join('')}</div>`

/** One device, large: `tv`, `laptop`, `pocket` (a phone on its side), `phone` (upright)
    or `corner` (upright, and the picture moves out of the way). */
export const screen = (kind, label = '') => {
  const upright = kind === 'corner' ? 'phone' : kind
  const inside = kind === 'corner' ? '<div class="talk"><i></i><i></i><i></i><i></i></div>' : ''
  return `<div class="one-screen ${kind}" ${label ? `role="img" aria-label="${escape(label)}"` : 'aria-hidden="true"'}><div class="device ${upright}">${devices[upright]}<div class="glass">${inside}<div class="picture">${art}</div>${kind === 'corner' ? '' : '<div class="line"><b></b><span><i></i></span></div>'}</div></div></div>`
}

/** The first picture of the sample video, no larger than the screen needs. */
export const poster = (sizes, attributes) =>
  `<picture><source type="image/avif" srcset="${[828, 1280, 1920].map((width) => `/night-signal-start-${width}.avif ${width}w`).join(', ')}" sizes="${sizes}"><img draggable="false" src="/night-signal-start.jpg" width="1280" height="720" ${attributes}></picture>`

/** The folded corner and the mark for each type of file. */
export const fileIcons = (symbols) =>
  `<svg width="0" height="0" aria-hidden="true" class="file-icons"><defs>
    <path id="file-paper" d="M11 1h28l24 24v44a10 10 0 0 1-10 10H11A10 10 0 0 1 1 69V11A10 10 0 0 1 11 1Z"/>
    ${[...symbols]
      .map(
        (name) =>
          `<symbol id="file-${name}" viewBox="0 0 64 80">
        <use href="#file-paper" fill="currentColor" fill-opacity=".09" stroke="currentColor" stroke-opacity=".4" stroke-width="1.5" stroke-linejoin="round"/>
        <path d="M39 1v15a9 9 0 0 0 9 9h15Z" fill="currentColor" opacity=".45"/>
        <svg x="15" y="29" width="34" height="34" viewBox="0 0 24 24">${icon(name)}</svg>
      </symbol>`,
      )
      .join('')}
  </defs></svg>`

// Logical window size in points, then the pixel widths available for the browser.
const macPanel = [1120, 630, [1120]]
const macos = {
  player: [1120, 630, [544, 896, 1120]],
  picture: macPanel,
  sound: macPanel,
  subtitles: macPanel,
  chapters: macPanel,
  playlist: macPanel,
  dialogue: [1120, 630, [672, 1120]],
  inline: [896, 504, [896]],
  pip: [376, 193, [376]],
  frames: [730, 411, [448, 730]],
  music: [592, 424, [592]],
  mini: [364, 124, [364]],
  finder: [896, 536, [896]],
  drop: [1120, 630, [828, 1440]],
  address: [480, 156, [960], 'themed'],
  welcome: [764, 412, [764], 'themed'],
  inspector: [360, 504, [720], 'themed'],
}

const panelShot = [1120, 630, [1440, 2240]]
const web = {
  player: [1120, 630, [828, 1440, 2240]],
  welcome: [672, 420, [1344], 'themed'],
  opened: [672, 420, [720, 1344]],
  touch: [844, 390, [844, 1688]],
  playlist: panelShot,
  chapters: panelShot,
  speed: panelShot,
  subtitles: panelShot,
}
const windows = { macos, web }

export const browserWindow = (picture) =>
  `<div class="browser-window"><div aria-hidden="true"><span>xvp.app</span></div>${picture}</div>`

/** An app window as it looks on the screen. Some come in light and in dark.
    `first` is for the one at the top of a page, which must not wait for the others. */
export const appWindow = (
  name,
  sizes,
  alt,
  { app = 'macos', first = false, panel = false } = {},
) => {
  const [width, height, widths, themed] = windows[app][name]
  const files = (look) =>
    widths.map((one) => `/${app}/${name}${look}-${one}.avif ${one}w`).join(', ')
  const usual = themed ? '-light' : ''
  const dark = themed
    ? `<source media="(prefers-color-scheme: dark)" srcset="${files('-dark')}" sizes="${sizes}">`
    : ''
  const closeup =
    panel && app === 'web'
      ? `<source media="(max-width: 47.99rem)" srcset="/${app}/${name}-720.avif" width="360" height="630">`
      : ''
  return `<picture class="app-window">${closeup}${dark}<img draggable="false" src="/${app}/${name}${usual}-${widths[0]}.avif" srcset="${files(usual)}" sizes="${sizes}" width="${width}" height="${height}" ${first ? 'fetchpriority="high"' : 'loading="lazy"'} alt="${escape(alt)}"></picture>`
}

/** The two halves of the mark part for a file, as on xvp.app. */
export const webDrop = (sizes) =>
  `<div class="web-drop">
    ${appWindow('welcome', sizes, 'On xvp.app, drop a video or choose a file to play it in the tab.', { app: 'web' })}
    ${appWindow('opened', sizes, '', { app: 'web' })}
    <div class="web-gate" aria-hidden="true">
      ${art}${art}<span>Let go to play</span>
      <svg viewBox="0 0 64 80"><use href="#file-paper" fill="#102e2a"/><use href="#file-Film"/></svg>
    </div>
  </div>`

/** Pictures in a row, each with its number, like the ones that the test lab reads back. */
export const frames = (first, count, rate, from) =>
  `<div role="img" aria-label="${count} pictures in a row, numbered ${first} to ${first + count - 1}, each a ${rate}th of a second after the one before."><ol class="frames" aria-hidden="true">${Array.from(
    { length: count },
    (_, index) =>
      `<li style="--n:${index}"><div>${art}<b>${first + index}</b></div><span>${(from + index / rate).toFixed(3)} s</span></li>`,
  ).join('')}</ol></div>`

/** A timeline that went past its end. */
export const past =
  '<div class="past" aria-hidden="true"><p><b>4:04</b> / 4:03</p><span></span></div>'

/** The logo's shape, large, behind words. */
export const backdrop = () => `<div class="backdrop" aria-hidden="true">${art}</div>`

/** What the engine did in one recorded session. */
export function session() {
  const { length, starts, picture, points } = JSON.parse(read('../data/session.json'))
  const x = (seconds) => ((seconds / length) * 1000).toFixed(1)
  const area = (at, top) => {
    const most = Math.max(...points.map((point) => point[at]))
    const y = (value) => (100 - (value / most) * top).toFixed(1)
    const steps = points.map((point, index) =>
      at === 1 && index && point[1] !== points[index - 1][1]
        ? `L${x(point[0])} ${y(points[index - 1][1])}L${x(point[0])} ${y(point[1])}`
        : `L${x(point[0])} ${y(point[at])}`,
    )
    return `M0 100${steps.join('')}L1000 100Z`
  }
  const lost = points.filter((point) => point[1] === 0)
  const [from, to] = [lost[0][0], lost.at(-1)[0] + 0.2]
  const slow = points.find((point, index) => index && point[1] < points[index - 1][1])
  const least = Math.min(...points.filter(([at]) => at > slow[0] && at < to + 5).map((p) => p[2]))
  const place = (a, b) => `left:${(a / length) * 100}%;width:${((b - a) / length) * 100}%`
  const parts = picture.map(([at, height], index) => {
    const until = picture[index + 1]?.[0] ?? length
    return `<span style="${place(at, until)}" data-height="${height}"><b>${height}p</b></span>`
  })
  const chart = (shape, name) =>
    `<svg class="${name}" viewBox="0 0 1000 100" preserveAspectRatio="none" aria-hidden="true"><path d="${shape}"/></svg>`
  return {
    lost: Math.round(to - from),
    least: Math.floor(least),
    html: `<figure class="session" role="img" aria-label="A recorded session of one minute. The connection slows down after ${Math.round(slow[0])} seconds and is gone for ${Math.round(to - from)}. The picture starts after ${starts.toFixed(1)} seconds, changes its quality ${picture.length - 1} times and never stops.">
  <div class="lane"><p>Connection</p><div>${chart(area(1, 92), 'offered')}<span class="mark" style="${place(slow[0], from)}">Slow</span><span class="mark fault" style="${place(from, to)}"><span>Gone</span></span></div></div>
  <div class="lane"><p>Stored ahead</p><div>${chart(area(2, 92), 'stored')}</div></div>
  <div class="lane shown"><p>Picture</p><div>${parts.join('')}</div></div>
  <i class="sweep"></i>
</figure>`,
  }
}

const sources = ['Files', 'HLS', 'DASH', 'Live streams', 'Subtitles']

/** Everything that comes in, one engine, every screen that it goes out to. */
export function streams(out) {
  const rows = (names) => names.map((name) => `<li>${name}</li>`).join('')
  const y = (index, count) => ((index + 0.5) / count) * 600
  const waist = (index, count) => 300 + (index - (count - 1) / 2) * 11
  const path = (from, to, a, b) =>
    `M${from} ${a.toFixed(1)}C${from + (to - from) * 0.55} ${a.toFixed(1)} ${from + (to - from) * 0.55} ${b.toFixed(1)} ${to} ${b.toFixed(1)}`
  const inward = sources.map((_, i) => path(0, 500, y(i, sources.length), waist(i, sources.length)))
  const outward = out.map((_, i) => path(1000, 500, y(i, out.length), waist(i, out.length)))
  const draw = (shapes, name) =>
    shapes
      .map(
        (d, i) =>
          `<path class="${name}${name === 'out' && out[i].next ? ' next' : ''}" style="--n:${i}" d="${d}"/>`,
      )
      .join('')
  return `<div class="streams">
  <ul>${rows(sources)}</ul>
  <div class="paths"><svg viewBox="0 0 1000 600" preserveAspectRatio="none" aria-hidden="true">${draw(inward, 'in')}${draw(outward, 'out')}</svg><p role="img" aria-label="XVP">${art}</p></div>
  <ul>${rows(out.map(({ name }) => name))}</ul>
</div>`
}

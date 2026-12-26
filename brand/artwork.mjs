import { readFileSync, mkdirSync, writeFileSync } from 'node:fs'
import { dirname } from 'node:path'

export const master = readFileSync('brand/master.svg', 'utf8')
export const [flow, letters] = ['flow', 'letters'].map(
  (id) => master.match(new RegExp(`id="${id}"[^>]+ d="([^"]+)"`))[1],
)
export const mint = '#67f9d1',
  deep = '#102e2a',
  teal = '#08765e',
  ink = '#111114',
  white = '#faf9fc'
export const mark = (color = mint) => `<path fill="${color}" d="${flow}"/>`
export const word = (color) =>
  `<path fill="none" stroke="${color}" stroke-width="14" stroke-linecap="round" stroke-linejoin="round" d="${letters}"/>`
export const group = (art, x, y, scale = 1) =>
  `<g transform="translate(${x} ${y}) scale(${scale})">${art}</g>`
export const rect = (w, h, fill, rx = 0) =>
  `<rect width="${w}" height="${h}" rx="${rx}" fill="${fill}"/>`
export const svg = (width, height, art) =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}">\n${art}\n</svg>\n`
export const tile = (radius = 0, field = deep) =>
  rect(112, 112, field, radius) + group(mark(), 14, 21, 0.7)
export function save(path, data) {
  mkdirSync(dirname(path), { recursive: true })
  writeFileSync(path, data)
}

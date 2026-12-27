import { cpSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { strFromU8, strToU8, zipSync } from 'fflate'
import { fileURLToPath } from 'node:url'
import { icon } from './components.mjs'
import { out } from './lib/out.mjs'

const source = '../../brand/'
const output = `${out}/guide/`
const read = (file) => readFileSync(source + file)

// The site rebuilds the packs from source. Run this module directly to refresh the offline guide.
const offline = process.argv[1] === fileURLToPath(import.meta.url)
const kits = (offline ? source : output) + 'kits/'
function archive(name, files) {
  const zip = zipSync(files, { level: 6, mtime: new Date(2000, 0, 1) })
  writeFileSync((name === 'xvp-flow' ? output : kits) + name + '.zip', zip)
}

function appleCatalog(platform) {
  const path = '../' + platform + '/Brand.xcassets/'
  const entries = readdirSync(path, { recursive: true })
    .filter((file) => /\.(png|svg)$|(^|\/)Contents\.json$/.test(file))
    .sort()
    .map((file) => ['Brand.xcassets/' + file, readFileSync(path + file)])
  if (platform === 'tvos') {
    for (const width of [1920, 2320]) {
      const file = 'Shelf' + width + '.svg'
      entries.push(['Sources/' + file, read('platforms/tvos/' + file)])
    }
  }
  archive('xvp-' + platform, Object.fromEntries(entries))
}

/** The icon and the signs from the Android app, and the colors that they name. */
function androidResources() {
  const folder = '../android/src/main/res/'
  const all = readdirSync(folder, { recursive: true }).sort()
  const signs = all.filter((file) => /^(drawable|mipmap)[^/]*\/xvp(_logo|_mark)?\.xml$/.test(file))
  const files = Object.fromEntries(
    signs.map((file) => ['res/' + file, readFileSync(folder + file)]),
  )
  const values = all.filter((file) => /^values\/.*\.xml$/.test(file))
  const colors = values.map((file) => readFileSync(folder + file, 'utf8')).join('\n')
  const names = Object.values(files).flatMap((file) => [
    ...strFromU8(file).matchAll(/@color\/(\w+)/g),
  ])
  const used = [...new Set(names.map(([, name]) => name))].map((name) => {
    const color = colors.match(new RegExp(`<color name="${name}">[^<]+</color>`))?.[0]
    if (!color) throw new Error(`The Android app has no color ${name}`)
    return `    ${color}\n`
  })
  if (!used.length) throw new Error('The Android icon has no background')
  files['res/values/xvp.xml'] = strToU8(`<resources>\n${used.join('')}</resources>\n`)
  return files
}

function platformFiles() {
  mkdirSync(kits, { recursive: true })
  for (const platform of ['windows', 'linux']) {
    const folder = 'platforms/' + platform + '/'
    const entries = readdirSync(source + folder, { recursive: true })
      .filter((name) => /\.(png|svg|ico)$|^README\.md$/.test(name))
      .sort()
      .map((name) => [name, read(folder + name)])
    archive('xvp-' + platform, Object.fromEntries(entries))
  }
  appleCatalog('ios')
  appleCatalog('tvos')
  cpSync('../macos/XVP.icns', kits + 'XVP.icns')
  archive('xvp-android', androidResources())
  archive('xvp-web', {
    'favicon.svg': read('svg/favicon.svg'),
    'favicon.png': read('png/favicon.png'),
    'xvp-touch.png': readFileSync('../../packages/xvp-web/public/assets/xvp-touch.png'),
    'symbol.svg': read('svg/mark.svg'),
    'symbol-light.svg': read('svg/mark-teal.svg'),
    'xvp.svg': read('svg/lockup-on-dark.svg'),
    'xvp-light.svg': read('svg/lockup-on-light.svg'),
  })
}

export function buildGuide() {
  mkdirSync(output, { recursive: true })
  const kit = { 'master.svg': read('master.svg') }
  for (const format of ['svg', 'png']) {
    for (const name of readdirSync(source + format).sort()) {
      if (!name.endsWith('.' + format)) continue
      const path = format + '/' + name
      cpSync(source + path, output + path)
      kit[path] = read(path)
    }
  }
  archive('xvp-flow', kit)
  platformFiles()
  for (const path of ['examples', 'master.svg', 'gallery.js'])
    cpSync(source + path, output + path, { recursive: true })
  // Keep the site controls and text styles above the standalone guide defaults.
  writeFileSync(output + 'flow.css', '@layer artwork {\n' + read('flow.css') + '\n}')
  const main = read('index.html')
    .toString()
    .match(/<main>([\s\S]*?)<\/main>/)?.[1]
  if (!main) throw new Error('Missing guide content')
  for (const [, file] of main.matchAll(/src="(platforms\/[a-zA-Z0-9._/-]+)"/g)) {
    cpSync(source + file, output + file)
  }
  const content = main
    .replace(/<img(?=\s)/g, '<img draggable="false"')
    .replace('<select id="asset"', '<select id="asset" aria-describedby="advice"')
    .replaceAll('<select ', '<select class="field" ')
    .replace(
      /<a id="(svg|png)" download ([^>]+)>[^<]+<\/a>/g,
      (_, format, attrs) =>
        `<a id="${format}" class="ui-button ${format === 'svg' ? 'primary' : ''}" download ${attrs}${format === 'png' ? ' aria-describedby="dimensions"' : ''}>${icon('Download')}${format.toUpperCase()}</a>`,
    )
    .replace(/<a class="pack" [^>]+>/g, (link) => link + icon('Download'))
  return content + '<script src="gallery.js" defer></script>'
}

if (offline) {
  process.chdir(fileURLToPath(new URL('.', import.meta.url)))
  platformFiles()
}

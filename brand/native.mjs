// macOS only. Regenerate the platform resources without changing project settings.
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { deep, flow, group, letters, mark, mint, rect, save, svg, tile, white } from './artwork.mjs'
import { png } from './export.mjs'
import './platforms.mjs'

const ios = 'apps/ios/Brand.xcassets'
const tv = 'apps/tvos/Brand.xcassets'
const android = 'apps/android/src/main/res'
const logo = readFileSync('brand/master.svg', 'utf8')
function catalog(path, content = {}) {
  save(
    path + '/Contents.json',
    JSON.stringify({ ...content, info: { author: 'xcode', version: 1 } }, null, 2) + '\n',
  )
}
for (const root of [ios, tv]) {
  catalog(root)
  const set = root + '/FlowLogo.imageset'
  save(set + '/FlowLogo.svg', logo)
  catalog(set, {
    images: [{ filename: 'FlowLogo.svg', idiom: 'universal' }],
    properties: { 'preserves-vector-representation': true },
  })
}
const app = ios + '/AppIcon.appiconset'
const iosImages = []
for (const [name, file] of [
  ['default', 'app'],
  ['dark', 'app-dark'],
  ['tinted', 'app-tinted'],
]) {
  save(app + '/' + name + '.png', readFileSync('brand/png/' + file + '.png'))
  const image = { filename: name + '.png', idiom: 'universal', platform: 'ios', size: '1024x1024' }
  if (name !== 'default') image.appearances = [{ appearance: 'luminosity', value: name }]
  iosImages.push(image)
}
catalog(app, { images: iosImages })

// Keep the mark and field separate for focus parallax.
const assets = tv + '/App Icon & Top Shelf Image.brandassets'
const tvAssets = []
function tvSet(folder, width, height, art, scales) {
  const images = scales.map((scale) => {
    const filename = 'art@' + scale + 'x.png'
    png(folder + '/' + filename, svg(width, height, art), width * scale)
    return { filename, idiom: 'tv', scale: scale + 'x' }
  })
  catalog(folder, { images })
}
for (const [width, height, scales] of [
  [400, 240, [1, 2]],
  [1280, 768, [1]],
]) {
  const filename = 'Flow' + width + '.imagestack'
  const stack = assets + '/' + filename
  tvAssets.push({ filename, idiom: 'tv', role: 'primary-app-icon', size: width + 'x' + height })
  const layers = []
  for (const [name, art] of [
    [
      'Symbol',
      group(mark(), width / 2 - height * 0.45, height / 2 - height * 0.375, height * 0.0075),
    ],
    ['Field', rect(width, height, deep)],
  ]) {
    const layer = name + '.imagestacklayer'
    layers.push({ filename: layer })
    catalog(stack + '/' + layer)
    tvSet(stack + '/' + layer + '/Content.imageset', width, height, art, scales)
  }
  catalog(stack, { layers })
}
for (const width of [1920, 2320]) {
  const filename = 'Shelf' + width + '.imageset'
  tvAssets.push({
    filename,
    idiom: 'tv',
    role: width === 1920 ? 'top-shelf-image' : 'top-shelf-image-wide',
    size: width + 'x720',
  })
  catalog(assets + '/' + filename, {
    images: [1, 2].map((scale) => ({
      filename: 'art@' + scale + 'x.png',
      idiom: 'tv',
      scale: scale + 'x',
    })),
  })
}
catalog(assets, { assets: tvAssets })
save(
  'brand/examples/tv-symbol.png',
  readFileSync(assets + '/Flow400.imagestack/Symbol.imagestacklayer/Content.imageset/art@1x.png'),
)

// Traditional macOS icon sizes include transparent margins around the tile.
const temp = mkdtempSync('brand/.icon-')
try {
  const set = temp + '/XVP.iconset'
  for (const size of [16, 32, 128, 256, 512])
    for (const scale of [1, 2]) {
      const name = 'icon_' + size + 'x' + size + (scale === 2 ? '@2x' : '') + '.png'
      png(set + '/' + name, svg(140, 140, group(tile(26), 14, 14)), size * scale)
    }
  save('brand/examples/mac-16.png', readFileSync(set + '/icon_16x16.png'))
  save('brand/examples/mac-64.png', readFileSync(set + '/icon_32x32@2x.png'))
  save('brand/examples/mac.png', readFileSync(set + '/icon_128x128@2x.png'))
  execFileSync('iconutil', ['-c', 'icns', set, '-o', 'apps/macos/XVP.icns'])
} finally {
  rmSync(temp, { recursive: true })
}

function vector(file, w, h, vw, vh, content) {
  save(
    android + '/drawable/' + file + '.xml',
    `<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="${w}dp" android:height="${h}dp"
    android:viewportWidth="${vw}" android:viewportHeight="${vh}">
${content}
</vector>
`,
  )
}
const symbol = `<path android:fillColor="${mint}" android:pathData="${flow}" />`
// Fit all four tips within the central 66 dp circle on adaptive launchers.
vector(
  'xvp',
  108,
  108,
  108,
  108,
  `    <group android:translateX="27" android:translateY="31.5" android:scaleX="0.45" android:scaleY="0.45">
        ${symbol}
    </group>`,
)
vector('xvp_mark', 30, 25, 120, 100, '    ' + symbol)
vector(
  'xvp_logo',
  83,
  25,
  332,
  100,
  `    ${symbol}
    <group android:translateX="146" android:translateY="22.4" android:scaleX="0.92" android:scaleY="0.92">
        <path android:strokeColor="${white}" android:strokeWidth="14" android:strokeLineCap="round"
            android:strokeLineJoin="round" android:pathData="${letters}" />
    </group>`,
)

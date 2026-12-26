// Run from the repository root with the workspace dependencies installed.
import { createCanvas, loadImage } from '@napi-rs/canvas'
import {
  deep,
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
} from './artwork.mjs'

async function render(art, width, height = width) {
  const sized = art.replace('<svg ', `<svg width="${width}" height="${height}" `)
  const canvas = createCanvas(width, height)
  const image = await loadImage(Buffer.from(sized))
  canvas.getContext('2d').drawImage(image, 0, 0)
  return canvas.toBuffer('image/png')
}

// The same centered signature fits both crops. No decoration behind the logo.
const tv = 'apps/tvos/Brand.xcassets/App Icon & Top Shelf Image.brandassets'
const signature = master.slice(master.indexOf('<path'), master.indexOf('</svg>'))
const swatches = [mint, teal, deep, ink, white]
  .map((color, i) => group(rect(224, 20, color), i * 224, 320))
  .join('')
const cover = svg(1120, 340, rect(1120, 320, ink) + group(signature, 311, 85, 1.5) + swatches)
save('brand/preview.png', await render(cover, 1120, 340))
for (const width of [1920, 2320]) {
  const art = svg(width, 720, rect(width, 720, deep) + group(signature, width / 2 - 332, 260, 2))
  save('brand/platforms/tvos/Shelf' + width + '.svg', art)
  for (const scale of [1, 2]) {
    const data = await render(art, width * scale, 720 * scale)
    save(`${tv}/Shelf${width}.imageset/art@${scale}x.png`, data)
    if (width === 2320 && scale === 1) save('brand/examples/tv-shelf.png', data)
  }
}

// ICO directory entries point at the PNG bytes for each display size.
function ico(images) {
  const header = Buffer.alloc(6 + images.length * 16)
  header.writeUInt16LE(1, 2)
  header.writeUInt16LE(images.length, 4)
  let offset = header.length
  images.forEach((image, index) => {
    const position = 6 + 16 * index
    const width = image.readUInt32BE(16)
    header[position] = header[position + 1] = width === 256 ? 0 : width
    header.writeUInt16LE(1, position + 4)
    header.writeUInt16LE(32, position + 6)
    header.writeUInt32LE(image.length, position + 8)
    header.writeUInt32LE(offset, position + 12)
    offset += image.length
  })
  return Buffer.concat([header, ...images])
}

const win = 'brand/platforms/windows/'
const start = svg(112, 112, tile(19))
const taskbar = (color) => svg(120, 120, group(mark(color), 0, 10))
const sizes = [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 256]
const defaults = []
for (const size of sizes) {
  const name = win + 'Assets/AppList.targetsize-' + size
  const image = await render(start, size)
  defaults.push(image)
  save(name + '.png', image)
  save(name + '_altform-unplated.png', await render(taskbar(), size))
  save(name + '_altform-lightunplated.png', await render(taskbar(teal), size))
}
save(win + 'XVP.ico', ico(defaults))
save(win + 'Start.svg', start)

// A shallow base and inset silhouette distinguish the desktop icon from the square iOS source.
const linux = 'brand/platforms/linux/hicolor/'
const id = 'com.xvpfoundation.xvp'
const launcher = svg(
  128,
  128,
  group(rect(104, 100, '#071714', 22), 12, 14) +
    group(rect(104, 96, deep, 22), 12, 12) +
    group(mark(), 22, 25, 0.7),
)
save(linux + 'scalable/apps/' + id + '.svg', launcher)
save(
  linux + 'symbolic/apps/' + id + '-symbolic.svg',
  svg(16, 16, group(mark('#2e3436'), 0.5, 1.75, 0.125)),
)
for (const size of [32, 48, 64, 128, 256, 512]) {
  save(`${linux}${size}x${size}/apps/${id}.png`, await render(launcher, size))
}

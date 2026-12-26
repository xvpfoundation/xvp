import { expect, test } from './browser.mjs'

// Four 16x16 I420 patches. The neutral endpoints separate limited and full
// range. The two chromatic patches separate BT.709 and BT.601 matrices.
const bars = Buffer.concat(
  [
    [16, 235, 105, 144],
    [128, 128, 65, 191],
    [128, 128, 208, 48],
  ].map((values, plane) => {
    const size = plane ? 8 : 16
    const row = Buffer.concat(values.map((value) => Buffer.alloc(size, value)))
    return Buffer.concat(Array(size).fill(row))
  }),
)

// A tiny seekable Matroska stream, generated in memory without an encoder.
// Every element below fits a two-byte EBML size. All clips have identical
// raw frames. Only the Colour fields change.
function clip({ fullRange, matrix }) {
  function tag(id, ...fields) {
    const data = Buffer.concat(fields.map((value) => Buffer.from(value)))
    const size = Buffer.alloc(2)
    size.writeUInt16BE(0x4000 + data.length)
    return Buffer.concat([Buffer.from(id, 'hex'), size, data])
  }
  function uint(value) {
    const data = Buffer.alloc(4)
    data.writeUInt32BE(value)
    return data
  }
  const header = tag('1a45dfa3', tag('4282', 'matroska'), tag('4287', [4]), tag('4285', [2]))
  const duration = Buffer.alloc(8)
  duration.writeDoubleBE(4000)
  const info = tag('1549a966', tag('4489', duration), tag('4d80', 'xvp'), tag('5741', 'xvp'))
  const color = tag(
    '55b0',
    tag('55b1', [matrix === 'bt709' ? 1 : 6]),
    tag('55b9', [fullRange ? 2 : 1]),
    tag('55ba', [13]), // sRGB transfer
    tag('55bb', [1]), // BT.709 primaries
  )
  const track = tag(
    'ae',
    tag('d7', [1]),
    tag('73c5', [1]),
    tag('83', [1]),
    tag('86', 'V_UNCOMPRESSED'),
    tag('23e383', uint(500000000)),
    tag('e0', tag('b0', [64]), tag('ba', [16]), tag('2eb524', 'I420'), color),
  )
  const grey = Buffer.alloc(bars.length, 128)
  const clusters = Array.from({ length: 8 }, (_, i) =>
    tag('1f43b675', tag('e7', uint(500 * i)), tag('a3', [0x81, 0, 0, 0x80], i < 4 ? grey : bars)),
  )
  return Buffer.concat([header, tag('18538067', info, tag('1654ae6b', track), ...clusters)])
}

test('software I420 retains SDR range and matrix on the frame painted after seeking', async ({
  page,
}) => {
  test.setTimeout(60000)
  await page.goto('/')
  await page.locator('#stats').click()
  await page.locator('#decode-mode').selectOption('software')
  await expect(page.locator('#decoder')).toHaveText('FFmpeg · WASM')
  await expect(page.locator('#state')).toHaveText('paused')
  await page.evaluate(() => {
    const draw = CanvasRenderingContext2D.prototype.drawImage
    CanvasRenderingContext2D.prototype.drawImage = function (frame, ...args) {
      const result = draw.call(this, frame, ...args)
      if (frame instanceof VideoFrame && this.canvas === part('#screen canvas'))
        window.painted = { timestamp: frame.timestamp, tags: frame.colorSpace.toJSON() }
      return result
    }
  })

  const controls = []
  for (const [matrix, fullRange] of [
    ['bt709', false],
    ['bt709', true],
    ['smpte170m', false],
  ]) {
    const colorSpace = { matrix, fullRange, primaries: 'bt709', transfer: 'iec61966-2-1' }
    const name = matrix + (fullRange ? '-full' : '-limited') + '.mkv'
    await page
      .locator('#file')
      .setInputFiles({ name, mimeType: 'video/x-matroska', buffer: clip(colorSpace) })
    await expect(page.locator('#name')).toHaveText(name)
    await expect(page.locator('#state')).toHaveText('paused')
    await expect(page.locator('#decoder')).toHaveText('FFmpeg · WASM')
    await page.locator('#seek').evaluate((slider) => {
      window.painted = undefined
      slider.valueAsNumber = 2
      slider.dispatchEvent(new Event('input'))
      slider.dispatchEvent(new Event('change'))
    })
    await page.waitForFunction(() => window.painted?.timestamp === 2000000)
    await expect(page.locator('#state')).toHaveText('paused')

    // Measure the browser's own tagged, transferred VideoFrame as the control.
    // Some engines normalize metadata or ignore a field during canvas drawing.
    const { actual, control } = await page.evaluate(
      ({ bytes, space }) => {
        const rgb = (ctx) =>
          [8, 24, 40, 56].flatMap((x) =>
            Array.from(ctx.getImageData(x, 8, 1, 1).data.subarray(0, 3)),
          )
        const frame = new VideoFrame(new Uint8Array(bytes), {
          format: 'I420',
          codedWidth: 64,
          codedHeight: 16,
          timestamp: 2000000,
          colorSpace: space,
        })
        const transferred = structuredClone(frame, { transfer: [frame] })
        const canvas = document.createElement('canvas')
        canvas.width = 64
        canvas.height = 16
        const ctx = canvas.getContext('2d', { alpha: false })
        ctx.drawImage(transferred, 0, 0)
        const reference = { tags: transferred.colorSpace.toJSON(), rgb: rgb(ctx) }
        transferred.close()
        return {
          actual: {
            tags: window.painted.tags,
            rgb: rgb(part('#screen canvas').getContext('2d')),
          },
          control: reference,
        }
      },
      { bytes: [...bars], space: colorSpace },
    )
    expect(actual.tags, name).toEqual(control.tags)
    expect(actual.rgb[3] - actual.rgb[0], name).toBeGreaterThan(180)
    for (const [index, value] of control.rgb.entries())
      expect(Math.abs(actual.rgb[index] - value), name + ' component ' + index).toBeLessThanOrEqual(
        3,
      )
    controls.push(control)
  }

  for (const [index, field] of [
    [1, 'fullRange'],
    [2, 'matrix'],
  ]) {
    const first = controls[0],
      other = controls[index]
    if (
      first.tags[field] === other.tags[field] ||
      first.rgb.every((v, i) => Math.abs(v - other.rgb[i]) <= 6)
    )
      test.info().annotations.push({
        type: 'browser limitation',
        description: 'Raw I420 control did not distinguish ' + field + ' in both metadata and RGB.',
      })
  }
})

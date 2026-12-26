// Read the playback lab’s five-bit, quarter-second timestamp from visible pixels.
export function readStamp() {
  const thumb = document.createElement('canvas')
  thumb.width = 100
  thumb.height = 50
  const context = thumb.getContext('2d')
  context.drawImage(document.querySelector('canvas'), 0, 0, 100, 50)
  const pixels = context.getImageData(0, 0, 100, 50).data
  let code = 0
  for (let bit = 0; bit < 5; bit++) if (pixels[4 * (202 + 5 * bit)] > 128) code |= 1 << bit
  return code / 4
}

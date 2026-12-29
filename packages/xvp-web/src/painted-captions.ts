import { position_captions } from '../generated/xvp.js'
import { imageLayers } from './bitmap-captions'
import type { CaptionCue } from './sdk'

/** A block of lines with one place on the picture. */
type Block = {
  cue: CaptionCue
  lines: string[]
  font: string
  color: string
  step: number
  width: number
  rtl: boolean
}

const RIGHT_TO_LEFT =
  /^\P{L}*[\p{Script=Arabic}\p{Script=Hebrew}\p{Script=Syriac}\p{Script=Thaana}]/u

/** Break a line where its language allows it, so that it fits. */
function wrap(ctx: CanvasRenderingContext2D, text: string, room: number) {
  if (ctx.measureText(text).width <= room) return [text]
  const lines: string[] = []
  let line = ''
  for (const { segment } of new Intl.Segmenter(undefined, { granularity: 'word' }).segment(text)) {
    if (line.trim() && ctx.measureText((line + segment).trimEnd()).width > room) {
      lines.push(line.trimEnd())
      line = ''
    }
    line += line ? segment : segment.trimStart()
  }
  return line ? [...lines, line] : lines
}

/**
 * Subtitles as a picture, for a window that shows no page. They have the words, places
 * and colors of the ones in the page. They are larger, because the window is small.
 */
export class PaintedCaptions {
  private readonly canvas = document.createElement('canvas')
  private readonly ctx = this.canvas.getContext('2d')
  private empty = true

  /** The overlay of the page has the style, and the subtitles that are pictures. */
  constructor(private readonly overlay: HTMLElement) {}

  render(cues: readonly CaptionCue[], width: number, height: number) {
    const { ctx, canvas, overlay } = this
    if (!ctx) return
    this.empty = true
    const pictures = imageLayers(overlay, height)
    if (!cues.length && !pictures.length) return
    const look = getComputedStyle(overlay)
    if (look.display === 'none' || overlay.style.clipPath) return
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width
      canvas.height = height
    } else ctx.clearRect(0, 0, width, height)
    let bottom = height * 0.94
    for (const { images, top: edge, scale, shift } of pictures) {
      if (edge > height / 2) bottom = Math.min(bottom, edge - 4)
      for (const picture of images) {
        const { left, top, width: w, height: h } = picture.style
        const [x, y, dx, dy] = [left, top, w, h].map((part) => parseFloat(part) / 100)
        ctx.drawImage(
          picture,
          ((x! - 0.5) * scale + 0.5) * width,
          y! * height * scale + shift,
          dx! * width * scale,
          dy! * height * scale,
        )
        this.empty = false
      }
    }
    const size = Math.max(0.07 * Math.min(width, height), 0.035 * Math.max(width, height))
    const blocks: Block[] = []
    const places = new Map<string, Block>()
    for (const cue of cues) {
      if (!cue.text.trim()) continue
      const { appearance: own } = cue
      const whole = cue.runs?.find(({ start, end }) => !start && end >= cue.text.length)
      const step =
        (cue.secondary ? size * 0.85 : Math.max(size * 0.7, own ? own.size * height : size)) * 1.3
      const font = [
        (own ?? whole)?.italic && 'italic',
        (own ?? whole)?.bold && 'bold',
        step / 1.3 + 'px',
        look.fontFamily,
      ]
      ctx.font = font.filter(Boolean).join(' ')
      const room = width * (cue.size ? Math.max(0.4, cue.size) : 1) * 0.92
      const lines = cue.text.split('\n').flatMap((line) => wrap(ctx, line, room))
      const wide = Math.max(...lines.map((line) => ctx.measureText(line).width)) + step * 0.5
      // Subtitles that share a place stand below one another.
      const key = cue.secondary
        ? 'secondary'
        : [cue.x, cue.y, cue.anchorX, cue.anchorY, cue.line, cue.region?.index].join()
      const block = !own?.scale && places.get(key)
      if (block) {
        block.lines.push(...lines)
        block.width = Math.max(block.width, wide)
        continue
      }
      const next = {
        cue,
        lines,
        font: ctx.font,
        color: look.getPropertyValue('--caption-color') || own?.color || whole?.color || look.color,
        step,
        width: wide,
        rtl: RIGHT_TO_LEFT.test(cue.text),
      }
      if (!own?.scale) places.set(key, next)
      blocks.push(next)
    }
    if (!blocks.length) return
    this.empty = false
    // Dialogue comes first. The others make room for it.
    const order = ({ cue }: Block) => (cue.secondary ? 1 : cue.x === undefined ? 0 : 2)
    blocks.sort((a, b) => order(a) - order(b))
    const rows = blocks.flatMap(({ cue, lines, step, width: w }) => {
      const h = lines.length * step
      const { x, y = 0, anchorX = 0, anchorY = 0, line } = cue
      if (x === undefined || cue.secondary) {
        bottom -= h
        return [(width - w) / 2, bottom, w, h, 0]
      }
      const left = x * width - anchorX * w
      if (line === undefined) return [left, y * height - anchorY * h, w, h, 1]
      return [left, y * (height - h) + (line < 0 ? line + 1 : line) * step, w, h, 1]
    })
    const placed = position_captions(width, height, new Float64Array(rows))
    ctx.textBaseline = 'middle'
    for (const [i, { cue, lines, font, color, step, width: w, rtl }] of blocks.entries()) {
      const [left, top] = placed
        ? [placed[2 * i]!, placed[2 * i + 1]!]
        : [rows[5 * i]!, rows[5 * i + 1]!]
      ctx.font = font
      ctx.direction = rtl ? 'rtl' : 'ltr'
      const align = cue.align ?? 'center'
      const side = align === 'center' ? 0 : align === 'left' || (align === 'start') !== rtl ? -1 : 1
      ctx.textAlign = side ? (side < 0 ? 'left' : 'right') : 'center'
      const { outline, shadow, opacity, rotation, scale, syllables } = cue.appearance ?? {}
      ctx.save()
      if (scale) {
        const x = left + w * (cue.anchorX ?? 0.5)
        const y = top + lines.length * step * (cue.anchorY ?? 0.5)
        ctx.translate(x, y)
        ctx.rotate((-rotation! * Math.PI) / 180)
        ctx.scale(...scale)
        ctx.translate(-x, -y)
        ctx.globalAlpha = opacity!
      }
      let offset = 0
      const background = look.getPropertyValue(
        outline?.radius ? '--caption-outlined-background' : '--caption-background',
      )
      for (const [n, line] of lines.entries()) {
        const long = ctx.measureText(line).width + step * 0.5
        const start = left + ((side + 1) / 2) * (w - long)
        ctx.fillStyle = background
        ctx.fillRect(start, top + n * step, long, step + 0.5)
        ctx.fillStyle = color
        const at = side ? (side < 0 ? start + step / 4 : start + long - step / 4) : start + long / 2
        const y = top + (n + 0.53) * step
        if (shadow?.offset || (!shadow && overlay.dataset.edge === 'shadow')) {
          const shift = shadow ? shadow.offset * height : step * 0.06
          ctx.fillStyle = shadow?.color ?? '#000'
          ctx.fillText(line, at + shift, y + shift)
          ctx.fillStyle = color
        }
        const ink = long - step * 0.5
        let stroke: string | CanvasGradient = outline?.color ?? '#000'
        if (syllables && line && ink > 0) {
          const index = cue.text.indexOf(line, offset)
          if (index >= 0) {
            offset = index + line.length
            const paint = (base: string, border: boolean) => {
              let fill: CanvasGradient | undefined
              const x = start + step / 4
              for (const part of syllables) {
                if (
                  part.end <= index ||
                  part.start >= offset ||
                  (border ? part.outline : part.progress === 1)
                )
                  continue
                const from = ctx.measureText(line.slice(0, Math.max(0, part.start - index))).width
                const end = ctx.measureText(line.slice(0, part.end - index)).width
                const edge = Math.min(1, (from + (end - from) * part.progress) / ink)
                const rest = border ? 'transparent' : part.secondary
                fill ??= ctx.createLinearGradient(x, 0, x + ink, 0)
                fill.addColorStop(edge, base)
                fill.addColorStop(edge, rest)
                fill.addColorStop(Math.min(1, end / ink), rest)
                fill.addColorStop(Math.min(1, end / ink), base)
              }
              return fill ?? base
            }
            if (!look.getPropertyValue('--caption-color')) ctx.fillStyle = paint(color, false)
            if (outline?.radius) stroke = paint(stroke, true)
          }
        }
        if (outline?.radius || (!outline && overlay.dataset.edge === 'outline')) {
          ctx.lineJoin = 'round'
          ctx.lineWidth = outline ? 2 * outline.radius * height : step * 0.1
          ctx.strokeStyle = stroke
          ctx.strokeText(line, at, y)
        }
        ctx.fillText(line, at, y)
      }
      ctx.restore()
    }
  }

  draw(target: CanvasRenderingContext2D) {
    if (!this.empty) target.drawImage(this.canvas, 0, 0)
  }
}

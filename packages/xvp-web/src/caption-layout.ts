import { position_captions } from '../generated/xvp.js'
import type { CaptionCue, CaptionRun } from './sdk'

/** Only the renderer chooses element names. Cue text always becomes text nodes. */
function content(box: HTMLElement, cue: CaptionCue) {
  const runs = cue.runs ?? []
  let offset = 0
  let i = 0
  // ASS syllables and formatting runs can cross. Keep one gradient per
  // syllable and split the nested formatting at its edges.
  function write(parent: HTMLElement, end: number) {
    while (offset < end) {
      const run = runs[i]
      if (!run || run.start > offset) {
        const stop = Math.min(end, run?.start ?? end)
        parent.append(cue.text.slice(offset, stop))
        offset = stop
        continue
      }
      let node = parent
      if (run.color) {
        node = parent.appendChild(document.createElement('span'))
        node.style.color = `var(--caption-color, ${run.color})`
      }
      for (const [enabled, tag] of [
        [run.bold, 'b'],
        [run.italic, 'i'],
        [run.underline, 'u'],
        [run.strike, 's'],
      ] as const) {
        if (enabled) node = node.appendChild(document.createElement(tag))
      }
      const stop = Math.min(end, run.end)
      node.append(cue.text.slice(offset, stop))
      offset = stop
      if (stop === run.end) i++
    }
  }
  for (const part of cue.appearance?.syllables ?? []) {
    write(box, part.start)
    const span = box.appendChild(document.createElement('span'))
    if (!part.outline) span.style.webkitTextStrokeWidth = '0'
    if (part.progress < 1) {
      const secondary = 'var(--caption-color, ' + part.secondary + ')'
      if (!part.progress) span.style.webkitTextFillColor = secondary
      else {
        const edge = part.progress * 100 + '%'
        span.style.backgroundImage =
          'linear-gradient(to right, currentColor ' + edge + ', ' + secondary + ' ' + edge + ')'
        span.style.backgroundClip = 'text'
        span.style.webkitTextFillColor = 'transparent'
      }
    }
    write(span, part.end)
  }
  write(box, cue.text.length)
}

export function decorations(
  data?: Uint16Array,
  colors?: Uint32Array,
  base?: number,
  original = base,
): CaptionRun[] | undefined {
  if (!data) return
  const runs: CaptionRun[] = []
  for (let i = 0; i < data.length; i += 3) {
    const flags = data[i + 2]!
    let color = colors?.[i / 3]
    // ASS also applies a leading primary override to the whole line.
    // Inherit that color and its alpha instead of painting it twice.
    if (color && base !== undefined && original !== undefined)
      color = color >>> 8 === original >>> 8 ? undefined : ((color & ~255) | (base & 255)) >>> 0
    if (!color && !flags) continue
    runs.push({
      start: data[i]!,
      end: data[i + 1]!,
      ...(color && { color: '#' + color.toString(16).padStart(8, '0') }),
      bold: !!(flags & 1),
      italic: !!(flags & 2),
      underline: !!(flags & 4),
      strike: !!(flags & 8),
    })
  }
  return runs.length ? runs : undefined
}

type Group = { element: HTMLElement; cue: CaptionCue }
type Rect = { left: number; top: number; right: number; bottom: number }
const GAP = 1
const overlap = (a: number, b: number) => (b - a > 1e-6 ? b - a : 0)
const mediaMap = new WeakMap<HTMLElement, HTMLVideoElement | HTMLCanvasElement>()

/** Pick the vertical offset in `[minTop, maxTop]` nearest to `blockTop` clear of obstacles. */
export function placeSecondBlock(
  blockTop: number,
  blockHeight: number,
  blockLeft: number,
  blockRight: number,
  minTop: number,
  maxTop: number,
  obstacles: readonly Rect[],
) {
  const upper = Math.max(minTop, maxTop)
  const clamp = (y: number) => Math.min(upper, Math.max(minTop, y))
  const target = clamp(blockTop)
  const span = (o: Rect) => Math.min(blockRight, o.right) - Math.max(blockLeft, o.left)
  const blockers = obstacles.filter(
    (o) => span(o) > Math.min(blockRight - blockLeft, o.right - o.left) / 1024,
  )
  if (!blockers.length) return target
  const candidates = [target, minTop, upper]
  for (const o of blockers)
    candidates.push(o.top - GAP - blockHeight, o.bottom + GAP, o.top - blockHeight, o.bottom)
  let [best, bestA, bestB, bestD] = [target, Infinity, Infinity, Infinity]
  for (const raw of candidates) {
    const y = clamp(raw)
    let [a, b] = [0, 0]
    for (const o of blockers) {
      const s = span(o)
      a += overlap(Math.max(y, o.top), Math.min(y + blockHeight, o.bottom)) * s
      b += overlap(Math.max(y, o.top - GAP), Math.min(y + blockHeight, o.bottom + GAP)) * s
    }
    const d = Math.abs(y - target)
    if (a < bestA || (a === bestA && (b < bestB || (b === bestB && d < bestD))))
      [best, bestA, bestB, bestD] = [y, a, b, d]
  }
  return best
}

// Measure only after the browser has shaped and wrapped the text. Recompute
// from authored anchors on every resize, never from a previous displacement.
function layout(
  overlay: HTMLElement,
  plane: HTMLElement,
  dialogue: HTMLElement[],
  groups: Group[],
  second: HTMLElement[] = [],
  secondTop?: number,
) {
  const picture = plane.getBoundingClientRect()
  const viewport = overlay.getBoundingClientRect()
  const left = Math.max(picture.left, viewport.left)
  const top = Math.max(picture.top, viewport.top)
  const width = Math.min(picture.right, viewport.right) - left
  const height = Math.min(picture.bottom, viewport.bottom) - top
  if (width <= 0 || height <= 0) return

  const scaleX = overlay.clientWidth > 0 ? viewport.width / overlay.clientWidth : 1
  const scaleY = overlay.clientHeight > 0 ? viewport.height / overlay.clientHeight : 1
  const custom = secondTop !== undefined && second.length > 0
  const obstacles: Rect[] = []
  const add = (r: DOMRect) =>
    r.width > 0 &&
    r.height > 0 &&
    obstacles.push({
      left: (r.left - viewport.left) / scaleX,
      top: (r.top - viewport.top) / scaleY,
      right: (r.right - viewport.left) / scaleX,
      bottom: (r.bottom - viewport.top) / scaleY,
    })
  const rows = new Float64Array((dialogue.length + groups.length) * 5)
  let offset = 0
  for (const element of dialogue) {
    const r = element.getBoundingClientRect()
    rows.set([r.left - left, r.top - top, r.width, r.height, 0], offset)
    if (custom) add(r)
    offset += 5
  }
  for (const { element, cue } of groups) {
    const r = element.getBoundingClientRect()
    let x = picture.left - left + cue.x! * picture.width - cue.anchorX! * r.width
    let y = picture.top - top + cue.y! * picture.height - cue.anchorY! * r.height
    if (cue.line !== undefined) {
      // Rust anchors the first and last lines to opposite edges. Advance
      // by the line box, independent of wrapping or the number of spans.
      // The serialized CSS value can differ from layout by a fraction of
      // a pixel. Use the actual extent so adjacent rows touch without overlap.
      const extent = cue.vertical ? r.width : r.height
      const nominal = parseFloat(getComputedStyle(element).lineHeight)
      const count = nominal > 0 ? Math.max(1, Math.round(extent / nominal)) : 1
      const step = extent / count
      const shift = (cue.line < 0 ? cue.line + 1 : cue.line) * step
      // Start at the visible edge. Clamping only the outermost line after
      // placement would push it into its neighbour when the picture is cropped.
      if (cue.vertical) x = cue.x! * (width - r.width) + (cue.vertical === 'rl' ? -shift : shift)
      else y = cue.y! * (height - r.height) + shift
    }
    rows.set([x, y, r.width, r.height, cue.vertical === 'rl' ? -2 : cue.vertical ? 2 : 1], offset)
    offset += 5
  }
  const positions = groups.length ? position_captions(width, height, rows) : undefined
  if (groups.length && !positions && !custom) return
  if (positions) {
    // Only translation changes. It cannot change an observed box's dimensions.
    offset = dialogue.length * 2
    for (let i = 0; i < groups.length; i++) {
      const px = positions[offset++]!
      const py = positions[offset++]!
      const x = (px + left - picture.left) / picture.width
      const y = (py + top - picture.top) / picture.height
      const g = groups[i]!.element
      g.style.translate = `${100 * x}cqw ${100 * y}cqh`
      if (custom)
        for (const el of g.style.overflow === 'hidden' ? [g] : g.children)
          add(el.getBoundingClientRect())
    }
  }
  if (!custom) return
  for (const canvas of overlay.querySelectorAll('[data-xvp-image-layer="0"] canvas'))
    add(canvas.getBoundingClientRect())
  let [blockL, blockR, blockH] = [Infinity, -Infinity, GAP * (second.length - 1)]
  const items = second.map((element) => {
    const r = element.getBoundingClientRect()
    const [w, h, l] = [r.width / scaleX, r.height / scaleY, (r.left - viewport.left) / scaleX]
    const cur = parseFloat(element.style.translate.split(' ')[1] ?? '') || 0
    blockL = Math.min(blockL, l)
    blockR = Math.max(blockR, l + w)
    blockH += h
    return { element, h, offsetTop: (r.top - viewport.top) / scaleY - cur }
  })
  const media = mediaMap.get(plane)
  const h0 = overlay.clientHeight
  const tr = media?.style.transform ?? ''
  const sideways = /rotate\((?:90|270)deg\)/.test(tr)
  const m = /translate\([^,]+,\s*([^%]+)%\).*scale\([^,]+,\s*([^)]+)\)/.exec(tr)
  const cy = h0 / 2 + (m ? (parseFloat(m[1]!) / 100) * (media?.clientHeight ?? 0) : 0)
  const baseH = sideways ? picture.width / scaleX : picture.height / scaleY
  const halfH = (baseH / 2) * (m ? Math.abs(parseFloat(m[2]!)) : 1)
  const [picTop, picBottom] = [Math.max(0, cy - halfH), Math.min(h0, cy + halfH)]
  if (picBottom <= picTop) return
  const css = getComputedStyle(overlay)
  const pad = (v: string) => parseFloat(v) || 0
  const minTop = Math.max(picTop, pad(css.paddingTop))
  const maxTop = Math.min(picBottom, h0 - pad(css.paddingBottom)) - blockH
  const target = picTop + secondTop * (picBottom - picTop)
  let y = placeSecondBlock(target, blockH, blockL, blockR, minTop, maxTop, obstacles)
  for (const { element, h, offsetTop } of items) {
    element.style.translate = `0 ${y - offsetTop}px`
    y += h + GAP
  }
}

/** Normal dialogue follows the control inset. Explicit WebVTT coordinates
 * use the fitted picture rectangle and stack boxes sharing an anchor. */
export function renderCues(
  overlay: HTMLElement,
  cues: CaptionCue[],
  fonts: WeakMap<CaptionCue, string>,
  announcements?: HTMLElement,
  secondTop?: number,
) {
  const fragment = document.createDocumentFragment()
  const groups = new Map<string, Group>()
  const dialogue: HTMLElement[] = []
  const fixed: HTMLElement[] = []
  const second: HTMLElement[] = []
  let plane: HTMLElement | undefined
  for (const cue of cues) {
    const box = document.createElement('span')
    box.dir = 'auto'
    if (cue.language) box.lang = cue.language
    box.style.cssText =
      'max-inline-size:95%;padding-inline:.25em;background:var(--caption-background)'
    const style = cue.appearance
    if (style) {
      box.style.fontSize = 'clamp(8px, ' + style.size * 100 + 'cqh, 120px)'
      box.style.color = 'var(--caption-color, ' + style.color + ')'
      if (style.opacity !== undefined) box.style.opacity = String(style.opacity)
      if (style.scale) {
        box.style.transformOrigin = cue.anchorX! * 100 + '% ' + cue.anchorY! * 100 + '%'
        box.style.transform =
          'rotate(' + -style.rotation! + 'deg) scale(' + style.scale.join(',') + ')'
      }
      if (style.outline) {
        if (style.outline.radius) box.style.background = 'var(--caption-outlined-background)'
        box.style.paintOrder = 'stroke fill'
        box.style.webkitTextStroke = `${200 * style.outline.radius}cqh ${style.outline.color}`
      }
      if (style.shadow) {
        const shift = style.shadow.offset * 100
        box.style.textShadow = shift ? `${shift}cqh ${shift}cqh ${style.shadow.color}` : 'none'
      }
      box.style.fontFamily = fonts.get(cue) ?? 'inherit'
      if (style.bold) box.style.fontWeight = 'bold'
      if (style.italic) box.style.fontStyle = 'italic'
      if (style.underline || style.strike)
        box.style.textDecorationLine = [
          style.underline ? 'underline' : '',
          style.strike ? 'line-through' : '',
        ]
          .join(' ')
          .trim()
    }
    content(box, cue)
    if (cue.secondary) {
      box.style.order = '-1'
      box.style.fontSize = '0.85em'
      box.setAttribute('aria-hidden', 'true')
      if (secondTop !== undefined)
        box.style.cssText +=
          ';position:absolute;top:0;left:0;right:0;margin-inline:auto;inline-size:fit-content'
      second.push(box)
    }
    if (cue.secondary || cue.x === undefined) {
      if (!cue.secondary) fixed.push(box)
      dialogue.push(box)
      fragment.append(box)
      continue
    }
    const { x, y = 0, anchorX = 0, anchorY = 0, vertical, size, align, region } = cue
    const key = [x, y, anchorX, anchorY, vertical, size, region?.index, cue.line].join('/')
    let group = groups.get(key)?.element
    if (!group) {
      group = document.createElement('div')
      group.style.cssText =
        'position:absolute;left:0;top:0;display:flex;flex-direction:column;max-block-size:100%;max-inline-size:100%;inline-size:max-content'
      if (region) {
        group.style.blockSize = region.lines + 'lh'
        group.style.overflow = 'hidden'
        // Non-scrolling regions clip the bottom in overflow. Scrolling
        // regions keep the most recent lines visible at the bottom.
        group.style.justifyContent = region.scrollUp ? 'end' : 'safe end'
      }
      if (vertical) group.style.writingMode = 'vertical-' + vertical
      if (size) group.style.inlineSize = size * 100 + '%'
      groups.set(key, { element: group, cue })
    }
    if (region) box.style.flexShrink = '0'
    box.style.maxInlineSize = '100%'
    box.style.textAlign = align ?? 'center'
    group.append(box)
  }
  const customSecond = secondTop !== undefined && second.length > 0
  if (customSecond || groups.size) {
    const viewport = document.createElement('div')
    viewport.style.cssText = 'position:absolute;inset:0;container-type:size'
    plane = viewport.appendChild(document.createElement('div'))
    plane.style.cssText =
      'position:absolute;left:50%;top:50%;translate:-50% -50%;container-type:size'
    for (const { element } of groups.values()) plane.append(element)
    fragment.append(viewport)
  }
  // The content box excludes the controls. Leave room for both languages at
  // large text sizes, including the 1px gaps between adjacent boxes.
  const paired = dialogue.length > 1 && cues.some((cue) => cue.secondary)
  overlay.style.containerType = paired ? 'size' : ''
  if (paired) {
    const scale = (box: HTMLElement) => (box.style.order === '-1' ? 0.85 : 1)
    const lines = dialogue.reduce(
      (sum, box) => sum + scale(box) * box.textContent.split('\n').length,
      0,
    )
    for (const box of dialogue) {
      const ratio = scale(box)
      const limit = (100 * ratio) / (1.35 * lines)
      box.style.fontSize = `min(${ratio}em, max(8px, ${limit}cqh - 1px))`
    }
  }
  if (announcements) {
    // The persistent text is the only accessible copy while announcing.
    // Replacing a styled box must not remove and add a still-active phrase.
    for (const child of fragment.children) {
      if (child.hasAttribute('aria-hidden')) continue
      child.setAttribute('aria-hidden', 'true')
      child.setAttribute('data-xvp-visual', '')
    }
    for (const child of Array.from(overlay.children)) if (child !== announcements) child.remove()
    overlay.append(fragment)
  } else overlay.replaceChildren(fragment)
  if (!plane) return
  const picture = plane
  const boxes = Array.from(groups.values())
  const primary = customSecond ? fixed : dialogue
  let currentTop = secondTop
  const place = (nextTop = currentTop) => {
    currentTop = nextTop
    layout(overlay, picture, primary, boxes, second, currentTop)
  }
  const observer = new ResizeObserver(() => place())
  // The overlay's content size also tracks the inset above the controls.
  observer.observe(overlay)
  observer.observe(plane)
  for (const element of dialogue) observer.observe(element)
  for (const { element } of boxes) observer.observe(element)
  return { plane, observer, place }
}

/** Use intrinsic dimensions, independent of the player's CSS pixel size. */
export function fitCues(plane: HTMLElement, picture: HTMLVideoElement | HTMLCanvasElement) {
  mediaMap.set(plane, picture)
  const width = 'videoWidth' in picture ? picture.videoWidth : picture.width
  const height = 'videoHeight' in picture ? picture.videoHeight : picture.height
  const { objectFit } = picture.style
  const ratio = width / height
  const mode = objectFit === 'cover' ? 'max' : 'min'
  const fill = !Number.isFinite(ratio) || ratio <= 0 || objectFit === 'fill'
  // An aspect override sizes the picture element itself in container units.
  const key = fill ? picture.style.width + '/' + picture.style.height : mode + ratio
  if (plane.dataset.fit === key) return
  plane.dataset.fit = key
  plane.style.width = fill ? picture.style.width || '100%' : `${mode}(100cqw, 100cqh * ${ratio})`
  plane.style.height = fill ? picture.style.height || '100%' : `${mode}(100cqh, 100cqw / ${ratio})`
}

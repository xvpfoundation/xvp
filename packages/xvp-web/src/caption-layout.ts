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

// Measure only after the browser has shaped and wrapped the text. Recompute
// from authored anchors on every resize, never from a previous displacement.
function layout(
  overlay: HTMLElement,
  plane: HTMLElement,
  dialogue: HTMLElement[],
  groups: Group[],
) {
  const picture = plane.getBoundingClientRect()
  const viewport = overlay.getBoundingClientRect()
  const left = Math.max(picture.left, viewport.left)
  const top = Math.max(picture.top, viewport.top)
  const width = Math.min(picture.right, viewport.right) - left
  const height = Math.min(picture.bottom, viewport.bottom) - top
  if (width <= 0 || height <= 0) return

  const rows = new Float64Array((dialogue.length + groups.length) * 5)
  let offset = 0
  for (const element of dialogue) {
    const r = element.getBoundingClientRect()
    rows.set([r.left - left, r.top - top, r.width, r.height, 0], offset)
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
  const positions = position_captions(width, height, rows)
  if (!positions) return
  // Only translation changes. It cannot change an observed box's dimensions.
  offset = dialogue.length * 2
  for (const { element } of groups) {
    const x = (positions[offset++]! + left - picture.left) / picture.width
    const y = (positions[offset++]! + top - picture.top) / picture.height
    element.style.translate = `${100 * x}cqw ${100 * y}cqh`
  }
}

/** Normal dialogue follows the control inset. Explicit WebVTT coordinates
 * use the fitted picture rectangle and stack boxes sharing an anchor. */
export function renderCues(
  overlay: HTMLElement,
  cues: CaptionCue[],
  fonts: WeakMap<CaptionCue, string>,
  announcements?: HTMLElement,
) {
  const fragment = document.createDocumentFragment()
  const groups = new Map<string, Group>()
  const dialogue: HTMLElement[] = []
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
    }
    if (cue.secondary || cue.x === undefined) {
      dialogue.push(box)
      fragment.append(box)
      continue
    }
    if (!plane) {
      const viewport = document.createElement('div')
      viewport.style.cssText = 'position:absolute;inset:0;container-type:size'
      plane = viewport.appendChild(document.createElement('div'))
      plane.style.cssText =
        'position:absolute;left:50%;top:50%;translate:-50% -50%;container-type:size'
      fragment.append(viewport)
    }
    const { x, y = 0, anchorX = 0, anchorY = 0, vertical, size, align, region } = cue
    const key = [x, y, anchorX, anchorY, vertical, size, region?.index, cue.line].join('/')
    let group = groups.get(key)?.element
    if (!group) {
      group = plane.appendChild(document.createElement('div'))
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
  const observer = new ResizeObserver(() => layout(overlay, picture, dialogue, boxes))
  // The overlay's content size also tracks the inset above the controls.
  observer.observe(overlay)
  observer.observe(plane)
  for (const element of dialogue) observer.observe(element)
  for (const { element } of boxes) observer.observe(element)
  return { plane, observer }
}

/** Use intrinsic dimensions, independent of the player's CSS pixel size. */
export function fitCues(plane: HTMLElement, picture: HTMLVideoElement | HTMLCanvasElement) {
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

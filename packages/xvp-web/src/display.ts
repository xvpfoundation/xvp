import { snapshot_size, valid_picture } from '../generated/xvp.js'
import type { Media } from './media'
import type { VideoStyle } from './sdk'
import { Ticker } from './ticker'

/** Clock readings for a tick driven by the display, in milliseconds. Rust paces
 * pictures with them. */
export type Refresh = {
  /** The animation frame's own timestamp. */
  display: number
  /** The same clock at the moment the tick started. */
  wall: number
}

/** Calls back when a picture can be due: at the next refresh of the display, or by a
 * timer while the page is hidden. */
export class Display {
  /** Cancels the tick that is on its way. */
  private pending?: () => void
  private ticker?: Ticker
  private rest?: number
  private lastTick = -Infinity

  constructor(private readonly draw: (refresh?: Refresh) => void) {
    document.addEventListener('visibilitychange', this.reschedule)
  }

  // An animation frame carries the display's timestamp. A timer tick has no
  // display to pace against.
  private frame = (display: number) => {
    this.pending = undefined
    this.draw({ display, wall: performance.now() })
  }
  private tick = () => {
    this.pending = undefined
    this.lastTick = performance.now()
    this.draw()
  }

  // Hidden tabs can round a 50 ms timer up to a second. If real audio
  // has been consumed since the last scheduled tick, service the pending
  // refill now. A visible page and a floating window keep their own cadence.
  consumed = () => {
    if (!this.pending || this.ticker || !document.hidden || performance.now() - this.lastTick < 50)
      return
    this.flush()
  }

  /** Refresh now instead of at the next animation frame. The first picture
   * after an open or a seek is painted as soon as it is decoded, so the
   * canvas holds it for a snapshot or a capture before the display's turn. */
  flush = () => {
    this.cancel()
    this.tick()
  }

  wake = () => {
    this.pending ??= this.request()
  }

  /** Look again after some milliseconds, unless a picture is due before. */
  after(milliseconds: number) {
    clearTimeout(this.rest)
    const look = () => this.pending || this.tick()
    this.rest = window.setTimeout(look, Math.ceil(milliseconds))
  }

  private request() {
    if (this.ticker) return this.ticker.after(this.tick)
    // Hidden documents can lose every animation callback. Keep the Rust
    // transport ticking for audio, seeks and opens while timers still run.
    if (document.hidden) {
      const timer = setTimeout(this.tick, 50)
      return () => clearTimeout(timer)
    }
    const frame = requestAnimationFrame(this.frame)
    return () => cancelAnimationFrame(frame)
  }

  private reschedule = () => {
    // A paused player also hands off its system timeline when visibility changes.
    this.cancel()
    this.wake()
  }

  private cancel() {
    this.pending?.()
    this.pending = undefined
  }

  /** Whether a window outside of the page shows the picture. It has to go on while the
   * page is hidden, or in a frame that is scrolled out of sight. */
  get elsewhere() {
    return Boolean(this.ticker)
  }
  set elsewhere(elsewhere) {
    if (elsewhere === this.elsewhere) return
    const waiting = Boolean(this.pending)
    this.cancel()
    this.ticker?.close()
    this.ticker = elsewhere ? new Ticker() : undefined
    if (waiting) this.wake()
  }

  detach() {
    this.elsewhere = false
    clearTimeout(this.rest)
    this.cancel()
    document.removeEventListener('visibilitychange', this.reschedule)
  }
}

export function videoStyle(elements: HTMLElement[], style: VideoStyle) {
  const {
    fit = 'contain',
    aspectRatio,
    rotation = 0,
    mirror = false,
    zoom = 1,
    panX = 0,
    panY = 0,
    brightness = 1,
    contrast = 1,
    saturation = 1,
  } = style
  if (
    !['contain', 'cover', 'fill'].includes(fit) ||
    ![0, 90, 180, 270].includes(rotation) ||
    (aspectRatio !== undefined &&
      (fit === 'fill' ||
        !Number.isFinite(aspectRatio) ||
        aspectRatio < 1 / 16 ||
        aspectRatio > 16)) ||
    ![brightness, contrast, saturation].every((n) => Number.isFinite(n) && n >= 0 && n <= 3) ||
    !(Number.isFinite(zoom) && zoom >= 1 && zoom <= 8) ||
    ![panX, panY].every((n) => Number.isFinite(n) && Math.abs(n) <= 1)
  )
    throw new RangeError('Invalid video adjustment.')
  // Size the unrotated surface inside the viewport. Container units follow
  // resizes and fullscreen changes without a measurement on each frame.
  const sideways = rotation === 90 || rotation === 270
  const w = sideways ? '100cqh' : '100cqw'
  const h = sideways ? '100cqw' : '100cqh'
  const bound = fit === 'cover' ? 'max' : 'min'
  for (const element of elements) {
    const css = element.style
    css.position = aspectRatio ? 'absolute' : ''
    css.left = css.top = aspectRatio ? '50%' : ''
    css.translate = aspectRatio ? '-50% -50%' : ''
    css.width = aspectRatio ? `${bound}(${w}, ${h} * ${aspectRatio})` : '100%'
    css.height = aspectRatio ? `${bound}(${h}, ${w} / ${aspectRatio})` : '100%'
    css.objectFit = aspectRatio ? 'fill' : fit
    element.style.transform =
      rotation || mirror || zoom !== 1 || panX || panY
        ? 'translate(' +
          panX * 100 +
          '%,' +
          panY * 100 +
          '%) rotate(' +
          rotation +
          'deg) scale(' +
          (mirror ? -zoom : zoom) +
          ',' +
          zoom +
          ')'
        : ''
    element.style.filter =
      brightness === 1 && contrast === 1 && saturation === 1
        ? ''
        : 'brightness(' + brightness + ') contrast(' + contrast + ') saturate(' + saturation + ')'
  }
}

// Apply the same pixel aspect ratio and orientation to playback and previews.
export function paintFrame(
  ctx: CanvasRenderingContext2D,
  frame: VideoFrame,
  geometry: Media['geometry'],
  maxSize?: number,
) {
  const { canvas } = ctx
  const width = geometry?.width ?? frame.displayWidth
  const height = geometry?.height ?? frame.displayHeight
  const scale = maxSize ? Math.min(1, maxSize / Math.max(width, height)) : 1
  const w = Math.max(1, Math.round(width * scale))
  const h = Math.max(1, Math.round(height * scale))
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w
    canvas.height = h
  }
  if (scale === 1 && !geometry) return ctx.drawImage(frame, 0, 0)
  ctx.setTransform(w / width, 0, 0, h / height, 0, 0)
  try {
    if (geometry) {
      const { a, b, c, d, e, f } = geometry.transform
      ctx.transform(a!, b!, c!, d!, e!, f!)
      ctx.drawImage(frame, 0, 0, geometry.drawWidth, geometry.drawHeight)
    } else ctx.drawImage(frame, 0, 0)
  } finally {
    ctx.resetTransform()
  }
}

/** Encode the unfiltered picture, excluding the host UI and caption overlay. */
export async function encodePicture(
  picture: HTMLVideoElement | HTMLCanvasElement,
  maxSize?: number,
) {
  const video = picture instanceof HTMLVideoElement
  if (video && picture.mediaKeys)
    throw new Error('Snapshots are unavailable for protected playback.')
  if (maxSize !== undefined && (!Number.isInteger(maxSize) || maxSize < 1 || maxSize > 2048))
    throw new RangeError('Choose a snapshot size from 1 to 2048 pixels.')
  const width = video ? picture.videoWidth : picture.width
  const height = video ? picture.videoHeight : picture.height
  const size =
    maxSize === undefined
      ? valid_picture(width, height)
        ? [width, height]
        : undefined
      : snapshot_size(width, height, maxSize)
  if (!size) throw new Error('Missing or oversized picture.')
  let canvas: HTMLCanvasElement
  if (video || width !== size[0] || height !== size[1]) {
    canvas = document.createElement('canvas')
    canvas.width = size[0]!
    canvas.height = size[1]!
    const context = canvas.getContext('2d')
    if (!context) throw new Error('Canvas is unavailable.')
    context.drawImage(picture, 0, 0, canvas.width, canvas.height)
  } else canvas = picture
  return new Promise<Blob>((resolve, reject) =>
    canvas.toBlob(
      (blob) => (blob ? resolve(blob) : reject(new Error('Could not encode the picture.'))),
      'image/png',
    ),
  )
}

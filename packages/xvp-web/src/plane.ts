import type { Media } from './media'

// Chromium only. A track whose pictures the page supplies.
type Generator = MediaStreamTrack & { writable: WritableStream<VideoFrame> }
type GeneratorClass = new (options: { kind: 'video' }) => Generator

export const generator = () =>
  (globalThis as { MediaStreamTrackGenerator?: GeneratorClass }).MediaStreamTrackGenerator

const HDR = new Set<string | null>(['pq', 'hlg'])
const WIDE = new Set<string | null>(['bt2020', 'smpte432'])

// A query stays current on its own, so one serves every picture.
let bright: MediaQueryList | undefined
let vivid: MediaQueryList | undefined

/** Whether a canvas would lose brightness or color that the display can show. */
function exceedsCanvas({ transfer, primaries }: VideoColorSpace) {
  if (HDR.has(transfer)) return (bright ??= matchMedia('(dynamic-range: high)')).matches
  return WIDE.has(primaries) && (vivid ??= matchMedia('(color-gamut: p3)')).matches
}

/** The decoder's own picture, tagged with the track's rotation and shape. */
function oriented(frame: VideoFrame, geometry: Media['geometry']) {
  if (!geometry) return frame.clone()
  const { a, b } = geometry.transform
  // The size goes in before the rotation and is reported after it.
  const next = new VideoFrame(frame, {
    rotation: (Math.round((Math.atan2(b!, a!) * 180) / Math.PI) + 360) % 360,
    displayWidth: geometry.drawWidth,
    displayHeight: geometry.drawHeight,
  } as VideoFrameInit)
  if (next.displayWidth === geometry.width && next.displayHeight === geometry.height) return next
  next.close()
  throw new Error('This browser cannot rotate the picture.')
}

/**
 * Shows pictures in a video element in place of the canvas, by default only
 * those in HDR and wide color.
 * A canvas holds standard range and sRGB, so it has to tone map and clip them.
 * The element hands the decoder's own picture to the browser's compositor,
 * which maps it to the display's brightness and color profile without a copy.
 *
 * The canvas catches up whenever the picture stops changing and before any
 * reader needs it, so snapshots never notice which of the two is visible.
 */
export class Plane {
  private video?: HTMLVideoElement
  private track?: Generator
  private writer?: WritableStreamDefaultWriter<VideoFrame>
  private last?: VideoFrame
  private geometry: Media['geometry']
  private idle?: number
  private visible = false
  private stale = false
  private broken = false
  /** Take every picture, to save the copy into the canvas. */
  always = false

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly paint: (frame: VideoFrame) => void,
  ) {}

  /** The element on screen, for the host's layout and picture adjustments. */
  get element() {
    return this.visible ? this.video : undefined
  }

  private usable(frame: VideoFrame) {
    return (
      !this.broken &&
      !!generator() &&
      this.canvas.isConnected &&
      (this.always || exceedsCanvas(frame.colorSpace))
    )
  }

  private start() {
    const Generator = generator()!
    const track = (this.track = new Generator({ kind: 'video' }))
    const video = (this.video = document.createElement('video'))
    video.muted = true
    video.playsInline = true
    video.disablePictureInPicture = true
    video.setAttribute('aria-hidden', 'true')
    video.style.cssText = 'position:absolute;inset:0;width:100%;height:100%;opacity:0'
    video.srcObject = new MediaStream([track])
    this.canvas.after(video)
    this.writer = track.writable.getWriter()
    void video.play().catch(() => {})
    // Pictures that arrive before the element plays are lost. Keep the canvas
    // on screen until the element has really shown one.
    video.requestVideoFrameCallback(() => {
      if (this.video !== video || !this.last) return
      video.style.cssText = this.canvas.style.cssText
      this.canvas.hidden = true
      this.visible = true
    })
    const repeat = () => {
      if (this.video !== video || this.visible) return
      try {
        this.write()
      } catch {
        return this.fail()
      }
      setTimeout(repeat, 50)
    }
    setTimeout(repeat, 50)
  }

  private write() {
    const { writer, last } = this
    if (!writer || !last) return
    // The stream closes what it takes.
    void writer.write(oriented(last, this.geometry)).catch(() => {
      if (this.writer === writer) this.fail()
    })
  }

  private fail() {
    this.broken = true
    this.hide()
  }

  /** Show a picture. False leaves it to the canvas. */
  show(frame: VideoFrame, geometry: Media['geometry']): boolean {
    if (!this.usable(frame)) {
      if (this.video) this.hide()
      return false
    }
    try {
      if (!this.video) this.start()
      this.last?.close()
      this.last = frame.clone()
      this.geometry = geometry
      this.write()
    } catch {
      this.fail()
      return false
    }
    if (!this.visible) return false
    this.stale = true
    clearTimeout(this.idle)
    this.idle = window.setTimeout(() => this.settle(), 150)
    return true
  }

  /** Bring the canvas up to date for a reader. The element stays on screen. */
  settle() {
    clearTimeout(this.idle)
    if (this.stale && this.last) this.paint(this.last)
    this.stale = false
  }

  /** Return the screen to the canvas, holding the same picture. */
  hide() {
    this.settle()
    if (this.visible) this.canvas.hidden = false
    this.visible = false
    this.last?.close()
    this.last = undefined
    const { video, writer, track } = this
    this.video = this.writer = this.track = undefined
    void writer?.close().catch(() => {})
    track?.stop()
    if (video) {
      video.srcObject = null
      video.remove()
    }
  }
}

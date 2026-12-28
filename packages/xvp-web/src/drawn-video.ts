import { generator } from './plane'
import { PaintedCaptions } from './painted-captions'
import type { CaptionCue, VideoStyle } from './sdk'

/** The longer side of the picture. The window of macOS grows to about 1800 pixels. */
const SIZE = 1920

type Feed = { track: MediaStreamTrack; push(): void; close(): void }

/** A track with the pictures of a canvas. */
function feed(canvas: HTMLCanvasElement): Feed {
  const Generator = generator()
  if (!Generator) {
    // The browser watches the canvas by itself.
    const [track] = canvas.captureStream().getVideoTracks()
    return { track: track!, push() {}, close: () => track!.stop() }
  }
  // Chromium captures a canvas only while its page is visible.
  const track = new Generator({ kind: 'video' })
  const writer = track.writable.getWriter()
  return {
    track,
    push() {
      const frame = new VideoFrame(canvas, { timestamp: Math.round(performance.now() * 1000) })
      // The stream closes what it takes.
      writer.write(frame).catch(() => frame.close())
    },
    close() {
      writer.close().catch(() => {})
      track.stop()
    },
  }
}

/** Whether this browser can put drawn pictures into a video element. */
export const canFeed = () =>
  Boolean(generator()) || typeof HTMLCanvasElement.prototype.captureStream === 'function'

/** What XVP draws, with its subtitles, as a video element. Browser features that work
 * only with such an element then work with every file. */
export class DrawnVideo {
  readonly element = document.createElement('video')
  private readonly ctx: CanvasRenderingContext2D
  private readonly feed: Feed
  private readonly captions: PaintedCaptions
  private readonly observer: MutationObserver
  /** Safari's window does not follow every new shape and then cuts the picture off. The
   * canvas keeps its first shape there, and another picture gets bars. Other browsers
   * give the window each new shape. */
  private readonly rigid = 'webkitSetPresentationMode' in this.element
  private size = SIZE
  private width = 0
  private height = 0
  private presented = -1
  private painted = -1
  /** Subtitles changed since they were painted. */
  private stale = true
  /** The look in the page changed since the last picture. */
  private restyled = true

  constructor(
    private readonly picture: HTMLCanvasElement,
    overlay: HTMLElement,
    private readonly cues: () => readonly CaptionCue[],
    private look: VideoStyle,
  ) {
    const ctx = document.createElement('canvas').getContext('2d', { alpha: false })
    if (!ctx) throw new Error('Canvas rendering is unavailable.')
    this.ctx = ctx
    this.captions = new PaintedCaptions(overlay)
    this.observer = new MutationObserver(() => (this.stale = true))
    this.observer.observe(overlay, { attributes: true, childList: true, subtree: true })
    this.paint()
    this.feed = feed(ctx.canvas)
    const { element } = this
    element.muted = true
    element.playsInline = true
    element.srcObject = new MediaStream([this.feed.track])
  }

  /** Keep enough pixels for the window on a Retina screen. Steps avoid
   * reallocating both canvases on every mouse move during a resize. */
  fit(window: PictureInPictureWindow) {
    if (this.rigid) return false
    const edge = Math.max(window.width, window.height) * devicePixelRatio
    if (!(edge > 0)) return false
    const size = Math.min(SIZE, Math.max(640, 320 * Math.ceil(edge / 320)))
    if (size === this.size) return false
    this.size = size
    this.restyled = true
    return true
  }

  set style(style: VideoStyle) {
    if (style === this.look) return
    this.look = style
    this.restyled = true
  }

  /** Resolves once the element has a picture. */
  async open(signal: AbortSignal) {
    const { element } = this
    const deadline = performance.now() + 4000
    element.play().catch(() => {})
    // Pictures that arrive before the element plays are lost.
    while (!element.videoWidth || element.readyState < element.HAVE_CURRENT_DATA) {
      if (performance.now() > deadline)
        throw new DOMException('The picture did not reach the window.', 'TimeoutError')
      this.refresh()
      await new Promise((resolve) => setTimeout(resolve, 25))
      signal.throwIfAborted()
    }
  }

  /** Take over what changed. Returns whether there was anything new to see. */
  update(presented: number) {
    this.presented = presented
    if (this.painted === presented && !this.stale && !this.restyled) return false
    this.refresh()
    return true
  }

  refresh() {
    this.paint()
    this.feed.push()
  }

  private paint() {
    const { ctx, picture, look } = this
    const { rotation = 0, mirror = false, zoom = 1, panX = 0, panY = 0 } = look
    const { brightness = 1, contrast = 1, saturation = 1 } = look
    const sideways = rotation % 180 !== 0
    const ratio = look.aspectRatio ?? (picture.width / picture.height || 16 / 9)
    const shape = sideways ? 1 / ratio : ratio
    const width = Math.max(2, 2 * Math.round((this.size * Math.min(1, shape)) / 2))
    const height = Math.max(2, 2 * Math.round((this.size * Math.min(1, 1 / shape)) / 2))
    const { canvas } = ctx
    if (this.width !== width || this.height !== height) {
      if (!this.width || !this.rigid) {
        canvas.width = width
        canvas.height = height
      }
      this.width = width
      this.height = height
      this.stale = true
    }
    const [w, h] = sideways ? [height, width] : [width, height]
    ctx.fillRect(0, 0, canvas.width, canvas.height)
    const fit = Math.min(canvas.width / width, canvas.height / height)
    ctx.save()
    ctx.translate((canvas.width - width * fit) / 2, (canvas.height - height * fit) / 2)
    ctx.scale(fit, fit)
    ctx.save()
    // The same steps as the transform in videoStyle().
    ctx.translate(width / 2 + panX * w, height / 2 + panY * h)
    ctx.rotate((rotation * Math.PI) / 180)
    ctx.scale(mirror ? -zoom : zoom, zoom)
    // Safari has no filters on a canvas.
    if (brightness !== 1 || contrast !== 1 || saturation !== 1)
      ctx.filter = `brightness(${brightness}) contrast(${contrast}) saturate(${saturation})`
    ctx.drawImage(picture, -w / 2, -h / 2, w, h)
    ctx.restore()
    if (this.stale) this.captions.render(this.cues(), width, height)
    this.captions.draw(ctx)
    ctx.restore()
    this.stale = this.restyled = false
    this.painted = this.presented
  }

  close() {
    this.observer.disconnect()
    this.feed.close()
    this.element.srcObject = null
    this.element.remove()
  }
}

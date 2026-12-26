import { valid_picture } from '../generated/xvp.js'
import type { VideoOutput, VideoStyle } from './sdk'

const reserved = new WeakSet<HTMLCanvasElement>()

// A host may retain the returned handle after detaching. Drop its
// references to the source, renderer and secondary document on close.
class View implements VideoOutput {
  private actions?: { draw: () => void; release: () => void }
  constructor(draw: () => void, release: () => void) {
    this.actions = { draw, release }
  }
  get active() {
    return !!this.actions
  }
  redraw() {
    this.actions?.draw()
  }
  close() {
    const actions = this.actions
    this.actions = undefined
    actions?.release()
  }
}

// Each secondary view uses an existing canvas. It never takes ownership
// of decoder frames, the host's window, audio or the main display.
export class VideoOutputs {
  private readonly views = new Set<VideoOutput>()
  private version = 0

  constructor(
    primary: HTMLCanvasElement,
    private readonly picture: () => HTMLCanvasElement,
  ) {
    reserved.add(primary)
  }

  attach(canvas: HTMLCanvasElement, fit: NonNullable<VideoStyle['fit']>): VideoOutput {
    const owner = canvas?.ownerDocument?.defaultView
    if (
      !owner ||
      !(canvas instanceof owner.HTMLCanvasElement) ||
      !canvas.isConnected ||
      reserved.has(canvas)
    )
      throw new TypeError('Expected an unused, mounted canvas.')
    if (!['contain', 'cover', 'fill'].includes(fit)) throw new TypeError('Invalid output fit.')
    if (this.views.size >= 2) throw new Error('At most two additional video outputs.')
    const valid = () =>
      canvas.width <= 8192 && canvas.height <= 8192 && valid_picture(canvas.width, canvas.height)
    if (!valid()) throw new RangeError('Invalid output size.')
    const ctx = canvas.getContext('2d', { alpha: false })
    if (!ctx) throw new Error('A 2D context is required.')
    const views = this.views
    const picture = this.picture
    const close = () => view.close()
    const release = () => {
      views.delete(view)
      reserved.delete(canvas)
      try {
        canvas.removeEventListener('contextlost', close)
        owner.removeEventListener('pagehide', close)
        ctx.reset()
      } catch {
        /* A closed document may have lost its context. */
      }
    }
    const draw = (): void => {
      try {
        if (
          !canvas.isConnected ||
          canvas.ownerDocument.defaultView !== owner ||
          owner.closed ||
          !valid() ||
          ctx.isContextLost?.()
        )
          return close()
        const source = picture()
        const { width: w, height: h } = canvas
        const x = w / source.width
        const y = h / source.height
        const scale = fit === 'cover' ? Math.max(x, y) : Math.min(x, y)
        const width = fit === 'fill' ? w : source.width * scale
        const height = fit === 'fill' ? h : source.height * scale
        ctx.setTransform(1, 0, 0, 1, 0, 0)
        if (fit === 'contain') {
          ctx.fillStyle = 'black'
          ctx.fillRect(0, 0, w, h)
        }
        ctx.drawImage(source, (w - width) / 2, (h - height) / 2, width, height)
      } catch {
        // A secondary surface failure must not stop primary playback.
        close()
      }
    }
    const view = new View(draw, release)
    ctx.reset()
    reserved.add(canvas)
    views.add(view)
    owner.addEventListener('pagehide', close)
    canvas.addEventListener('contextlost', close)
    view.redraw()
    if (!view.active) throw new Error('Could not render on this video output.')
    return view
  }

  get active() {
    return this.views.size > 0
  }

  invalidate() {
    this.version++
  }

  drawn() {
    if (!this.views.size) return
    const version = ++this.version
    queueMicrotask(() => {
      if (version !== this.version) return
      for (const view of this.views) view.redraw()
    })
  }

  clear() {
    this.invalidate()
    for (const view of this.views) view.close()
  }
}

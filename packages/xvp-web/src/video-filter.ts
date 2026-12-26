import { valid_picture } from '../generated/xvp.js'
import { Shader, shaderSettings } from './shader'
import type { VideoFilter, VideoShader } from './sdk'

function surface(width: number, height: number) {
  const canvas = new OffscreenCanvas(width, height)
  const context = canvas.getContext('2d', { alpha: false })
  if (!context) throw Error('Filter surface unavailable.')
  return context
}

// Keep one pristine picture for snapshots, paused edits and fallback. Never
// lend the actual player canvas or a frame owned by the Rust output queue.
export class PictureFilter {
  private original?: CanvasRenderingContext2D
  private scratch?: OffscreenCanvasRenderingContext2D
  private shader?: Shader
  private callback?: VideoFilter
  private version = 0
  private rendering = false
  failed = false

  constructor(
    private readonly output: CanvasRenderingContext2D,
    private readonly wake: () => void,
  ) {}

  get active() {
    return !!this.original
  }

  get source() {
    return this.target.canvas
  }

  get target() {
    return this.original ?? this.output
  }

  private show(picture: HTMLCanvasElement | OffscreenCanvas) {
    const canvas = this.output.canvas
    if (canvas.width !== picture.width) canvas.width = picture.width
    if (canvas.height !== picture.height) canvas.height = picture.height
    this.output.drawImage(picture, 0, 0)
  }

  reset() {
    this.version++
    this.shader?.close()
    this.shader = undefined
    this.callback = undefined
    this.original = undefined
    this.scratch = undefined
    this.failed = false
  }

  set(callback: VideoFilter | null, position: number) {
    if (this.rendering) throw new Error('Cannot replace an active filter from its callback.')
    if (callback !== null && typeof callback !== 'function')
      throw new TypeError('Expected a video filter or null.')
    if (!callback) {
      if (this.original) this.show(this.original.canvas)
      this.reset()
    } else {
      this.capture()
      this.shader?.close()
      this.shader = undefined
      this.failed = false
      this.callback = callback
      this.drawn(position)
    }
    this.wake()
  }

  private capture() {
    if (!this.original) {
      const { canvas } = this.output
      if (!valid_picture(canvas.width, canvas.height)) throw new RangeError('Invalid filter size.')
      const original = document.createElement('canvas')
      original.width = canvas.width
      original.height = canvas.height
      const context = original.getContext('2d', { alpha: false })
      if (!context) throw new Error('Filter surface unavailable.')
      context.drawImage(canvas, 0, 0)
      this.original = context
    }
  }

  private fallback() {
    this.show(this.source)
    this.reset()
    this.failed = true
    this.wake()
  }

  setShader(options: VideoShader | null, position: number) {
    if (options === null) return this.set(null, position)
    if (this.rendering) throw new Error('Cannot replace an active filter from its callback.')
    const settings = shaderSettings(options)
    if (this.shader?.settings.source === settings.source) {
      this.shader.settings = settings
    } else {
      const shader = new Shader(settings, () => {
        if (this.shader === shader) this.fallback()
      })
      try {
        this.capture()
      } catch (error) {
        shader.close()
        throw error
      }
      this.shader?.close()
      this.shader = shader
    }
    this.scratch = undefined
    this.callback = undefined
    this.failed = false
    this.drawn(position)
    this.wake()
  }

  invalidate() {
    this.version++
  }

  drawn(position: number) {
    const callback = this.callback
    const shader = this.shader
    if (!callback && !shader) return
    const version = ++this.version
    // A draw occurs inside a mutable Rust queue borrow. Wait for the
    // refresh to return before running host code that can seek or close.
    queueMicrotask(() => {
      if (version !== this.version) return
      try {
        const original = this.source
        const { width, height } = original
        if (!valid_picture(width, height))
          throw new Error('Filter dimensions exceed the picture budget.')
        if (shader) {
          this.show(shader.draw(original, position))
          return
        }
        if (!callback) return
        if (this.scratch?.canvas.width !== width || this.scratch.canvas.height !== height)
          this.scratch = surface(width, height)
        const target = this.scratch
        target.reset()
        target.drawImage(original, 0, 0)
        this.rendering = true
        const result: unknown = callback(target, position)
        if (result && typeof (result as PromiseLike<unknown>).then === 'function') {
          void Promise.resolve(result).catch(() => {})
          throw new Error('Filters must draw synchronously.')
        }
        if (
          target.canvas.width !== width ||
          target.canvas.height !== height ||
          target.isContextLost?.()
        )
          throw new Error('Filter surface changed.')
        if (version === this.version) this.show(target.canvas)
      } catch {
        if (version !== this.version) return
        this.fallback()
      } finally {
        this.rendering = false
      }
    })
  }
}

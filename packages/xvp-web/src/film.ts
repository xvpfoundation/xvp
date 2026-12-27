import { FilmCadence } from '../generated/files.js'
import { valid_picture } from '../generated/xvp.js'
import type { Media } from './media'

export type FieldOrder = 'top-first' | 'bottom-first'

// Restrict reconstruction to decoders in WebAssembly. A platform
// decoder may already have blended or reordered the interlaced rows.
export function checkFilm(media: Media, order: FieldOrder) {
  if (order !== 'top-first' && order !== 'bottom-first') throw new TypeError('Invalid field order.')
  const video = media.video
  if (
    !video ||
    typeof media.videoDecoder !== 'string' ||
    video.rotation ||
    video.height % 2 ||
    !valid_picture(video.width, video.height) ||
    typeof OffscreenCanvas === 'undefined'
  )
    throw new Error('Use an unrotated software video with even height.')
  new FilmCadence(media.fps, media.origin, media.origin).free()
}

export class Film {
  private readonly cadence: FilmCadence
  private held?: VideoFrame
  private surface?: OffscreenCanvasRenderingContext2D
  constructor(
    private readonly order: FieldOrder,
    media: Media,
    target: number,
  ) {
    this.cadence = new FilmCadence(media.fps, media.origin, target)
  }

  get start() {
    return this.cadence.start()
  }

  read(frame: VideoFrame) {
    try {
      const action = this.cadence.accept(frame.timestamp)
      if (action === 'skip') return
      if (action === 'retain') {
        this.held = frame
        return
      }
      const timestamp = this.cadence.timestamp()
      if (action === 'picture') return new VideoFrame(frame, { timestamp })
      const { displayWidth: width, displayHeight: height } = frame
      const previous = this.held
      if (
        !previous ||
        !valid_picture(width, height) ||
        height % 2 ||
        previous.displayWidth !== width ||
        previous.displayHeight !== height
      )
        throw new Error('Incompatible telecine fields.')
      let ctx = this.surface
      if (!ctx || ctx.canvas.width !== width || ctx.canvas.height !== height) {
        const canvas = new OffscreenCanvas(width, height)
        ctx = canvas.getContext('2d', { alpha: false }) ?? undefined
        if (!ctx) throw new Error('Cannot reconstruct film frames.')
        this.surface = ctx
      }
      ctx.drawImage(previous, 0, 0)
      ctx.save()
      try {
        ctx.beginPath()
        for (let y = this.order === 'top-first' ? 0 : 1; y < height; y += 2)
          ctx.rect(0, y, width, 1)
        ctx.clip()
        ctx.drawImage(frame, 0, 0)
      } finally {
        ctx.restore()
        previous.close()
        this.held = undefined
      }
      return new VideoFrame(ctx.canvas, { timestamp })
    } finally {
      if (frame !== this.held) frame.close()
    }
  }

  finish() {
    if (!this.cadence.complete()) throw new Error('Incomplete 2:3 telecine sequence.')
  }

  dispose() {
    this.held?.close()
    this.held = undefined
    this.surface = undefined
    this.cadence.free()
  }
}

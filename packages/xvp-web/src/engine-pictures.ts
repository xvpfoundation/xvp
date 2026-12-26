import type { StreamEngine } from '../generated/xvp.js'
import { Remuxer, usesFFmpeg } from './codecs'
import { paintFrame } from './display'
import { inspect, type Media } from './media'
import { drawPicture } from './preview'
import { anySignal } from './signals'

type Bytes = Uint8Array<ArrayBuffer>

/** Where the engine found a picture: in a grid on an image, or in some video. */
export type Place = { media: number; bytes: Bytes } & (
  { column: number; row: number; columns: number; rows: number } | { setup?: Bytes; at: number }
)

type Opened = { media: number; image?: ImageBitmap; file?: Blob; video?: Media }

/** Pictures from any moment of a stream. The engine finds and loads what shows
 * it, and this draws them one after another. */
export class EnginePictures {
  private busy: Promise<unknown> = Promise.resolve()
  private answer?: (place?: Place) => void
  /** What the last picture came from, for others close to it. */
  private last?: Opened
  private remuxer?: Remuxer

  constructor(
    private readonly engine: StreamEngine,
    private readonly signal: AbortSignal,
  ) {
    signal.addEventListener('abort', () => this.release(), { once: true })
  }

  draw(seconds: number, maxSize: number, signal: AbortSignal) {
    const stop = anySignal([this.signal, signal])
    const drawing = this.busy.then(() => this.next(seconds, maxSize, stop))
    this.busy = drawing.catch(() => {})
    return drawing
  }

  /** The engine found the picture, or there is none. */
  found(place?: Place) {
    this.answer?.(place)
  }

  private find(seconds: number, signal: AbortSignal) {
    signal.throwIfAborted()
    return new Promise<Place | undefined>((resolve, reject) => {
      const stop = () => {
        this.answer = undefined
        // The engine ends together with the stream.
        if (!this.signal.aborted) this.engine.preview()
        reject(signal.reason)
      }
      signal.addEventListener('abort', stop, { once: true })
      this.answer = (place) => {
        this.answer = undefined
        signal.removeEventListener('abort', stop)
        resolve(place)
      }
      this.engine.preview(seconds)
    })
  }

  private async next(seconds: number, maxSize: number, signal: AbortSignal) {
    const place = await this.find(seconds, signal)
    if (!place) throw new Error('This stream has no picture for that time.')
    const { image, file, video } = await this.open(place, signal)
    signal.throwIfAborted()
    const canvas = document.createElement('canvas')
    const context = canvas.getContext('2d')
    if (!context) throw new Error('Canvas is unavailable.')
    if (image && 'columns' in place) {
      const [w, h] = [image.width / place.columns, image.height / place.rows]
      const scale = Math.min(1, maxSize / Math.max(w, h))
      canvas.width = Math.max(1, Math.round(w * scale))
      canvas.height = Math.max(1, Math.round(h * scale))
      const [x, y] = [place.column * w, place.row * h]
      context.drawImage(image, x, y, w, h, 0, 0, canvas.width, canvas.height)
    } else if (file && video && 'at' in place) {
      const at = Math.min(place.at, video.duration)
      await drawPicture(file, video, at, signal, (frame) =>
        paintFrame(context, frame, video.geometry, maxSize),
      )
    }
    return canvas
  }

  private async open(place: Place, signal: AbortSignal): Promise<Opened> {
    const { media, bytes } = place
    if (this.last?.media === media) return this.last
    let opened: Opened
    if ('columns' in place) opened = { media, image: await createImageBitmap(new Blob([bytes])) }
    else {
      const transport = !place.setup && bytes[0] === 0x47
      const file =
        transport && !usesFFmpeg()
          ? await this.convert(bytes, signal)
          : new Blob(place.setup ? [place.setup, bytes] : [bytes])
      opened = { media, file, video: await inspect(file, signal) }
    }
    this.release()
    this.last = opened
    // The stream can have closed in the meantime.
    if (this.signal.aborted) this.release()
    return opened
  }

  /** Without FFmpeg nothing reads a transport segment as a file. */
  private async convert(bytes: Bytes, signal: AbortSignal) {
    this.remuxer ??= new Remuxer(this.signal)
    const fragment = await this.remuxer.convert(new File([bytes], 'media'), signal)
    return new Blob([fragment.bytes])
  }

  private release() {
    this.last?.image?.close()
    this.last?.video?.plan.free()
    this.last = undefined
  }
}

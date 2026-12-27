import { ReverseClock, ReverseWindow } from '../generated/files.js'
import type { Media } from './media'
import { pictureReader } from './pictures'
import type { Source } from './source'

function release(frames: VideoFrame[]) {
  for (const frame of frames) frame.close()
  frames.length = 0
}

/** Decode the preceding interval while displaying the current one. Each
 * batch owns at most 60 pictures and 32 MiB of estimated frame storage. */
export class Reverse {
  private readonly stop = new AbortController()
  private readonly clock = new ReverseClock()
  private current: VideoFrame[] = []
  private pending?: VideoFrame[]
  private finished = false
  private received = false
  private waiting = true
  private edge: number
  private error?: Error
  /** Who decodes what, which is only the pictures. */
  media: Media

  constructor(
    private readonly file: Source,
    media: Media,
    public position: number,
    private readonly wake: () => void,
    private readonly resolve: (complete: boolean) => void,
    private readonly reject: (reason: unknown) => void,
  ) {
    const videoDecoder = media.videoDecoder === 'own' ? 'own' : 'software'
    this.media = { ...media, videoDecoder, audioDecoder: undefined }
    this.edge = position
    void this.load()
  }

  private async load(): Promise<void> {
    const signal = this.stop.signal
    const frames: VideoFrame[] = []
    try {
      const plan = new ReverseWindow(this.media.origin, this.edge)
      try {
        const reader = pictureReader(this.file, this.media, plan.seek_time(), signal)
        try {
          for (let n = 0; ; n++) {
            if (n >= 4096) throw Error('Reverse decode limit reached.')
            const { done, value: frame } = await reader.read()
            if (done) break
            let owned = false
            try {
              signal.throwIfAborted()
              const bytes = frame.codedWidth * frame.codedHeight * 4
              if (bytes > 32 * 1024 * 1024) throw Error('Picture too large for reverse playback.')
              const retire = plan.push(frame.timestamp, bytes)
              if (retire === undefined) break
              if (retire < 0) continue
              for (let i = 0; i < retire; i++) frames.shift()!.close()
              frames.push(frame)
              owned = true
            } finally {
              if (!owned) frame.close()
            }
          }
        } finally {
          await reader.cancel().catch(() => {})
        }
        signal.throwIfAborted()
        if (!this.received && !frames.length) throw Error('No reverse pictures available.')
        this.received = true
        this.edge = plan.edge() ?? 0
        this.pending = frames
      } finally {
        plan.free()
      }
    } catch (error) {
      release(frames)
      if (signal.aborted) return
      if (this.media.videoDecoder === 'own') {
        // Another decoder may know what this one does not.
        this.media = { ...this.media, videoDecoder: 'software' }
        return this.load()
      }
      this.error = error instanceof Error ? error : Error('Could not decode reverse video.')
    }
    this.wake()
  }

  get needsTick() {
    return !this.waiting || Boolean(this.pending || this.error)
  }

  tick(speed: number, draw: (frame: VideoFrame) => void) {
    if (this.error) throw this.error
    if (!this.current.length && this.pending) {
      this.current = this.pending
      this.pending = undefined
      if (this.edge > 0) void this.load()
      else this.finished = true
    }
    const frame = this.current.at(-1)
    this.waiting = !frame
    if (!frame) return this.finished ? 'complete' : 'buffering'
    const position = (frame.timestamp - Math.round(this.media.origin * 1e6)) / 1e6
    if (this.clock.due(position, performance.now() / 1000, speed)) {
      this.current.pop()
      try {
        draw(frame)
        this.position = position
      } finally {
        frame.close()
      }
    }
    return 'playing'
  }

  dispose(complete = false, error?: unknown, reason?: DOMException) {
    this.stop.abort(reason)
    this.clock.free()
    release(this.current)
    if (this.pending) release(this.pending)
    if (error !== undefined) this.reject(error)
    else this.resolve(complete)
  }
}

import { isSecure } from './requests'
import { mediaURL } from './source'

type AirPlayVideo = HTMLVideoElement & {
  webkitShowPlaybackTargetPicker?: () => void
  webkitCurrentPlaybackTargetIsWireless?: boolean
}

/** The address that a receiver gets. It never sees a fragment. */
export function castFile(value: string | URL) {
  const url = new URL(value, document.baseURI)
  if (url.search || !/\.mp4$/i.test(url.pathname) || !isSecure(url))
    throw new TypeError('Expected a public HTTPS MP4 URL without a query.')
  return mediaURL(url.href)
}

// Only created for an explicit, receiver-readable source. The browser
// owns device pairing and the native element keeps the playback timeline.
export class Cast {
  private watch?: AbortController
  private pending = false
  available?: boolean

  constructor(
    private readonly video: AirPlayVideo,
    private readonly signal: AbortSignal,
    private readonly wake: () => void,
  ) {
    const remote = video.remote
    if (typeof remote?.prompt === 'function') {
      for (const event of ['connecting', 'connect', 'disconnect'])
        remote.addEventListener(event, wake, { signal })
    } else if (video.webkitShowPlaybackTargetPicker) {
      video.addEventListener('webkitcurrentplaybacktargetiswirelesschanged', wake, { signal })
    }
    signal.addEventListener('abort', () => this.stop(), { once: true })
  }

  get state() {
    if (this.signal.aborted) return
    if (typeof this.video.remote?.prompt === 'function') return this.video.remote.state
    if (this.video.webkitShowPlaybackTargetPicker)
      return this.video.webkitCurrentPlaybackTargetIsWireless ? 'connected' : 'disconnected'
    return 'unsupported'
  }

  private stop() {
    this.watch?.abort()
    this.watch = undefined
    this.available = undefined
  }

  async discover(enabled: boolean) {
    this.signal.throwIfAborted()
    if (!enabled) {
      this.stop()
      this.wake()
      return
    }
    if (this.watch) throw new Error('Already watching for receivers.')
    const watch = (this.watch = new AbortController())
    const { signal } = watch
    const update = (available: boolean) => {
      if (signal.aborted) return
      this.available = available
      this.wake()
    }
    try {
      const remote = this.video.remote
      if (typeof remote?.watchAvailability === 'function') {
        const id = await remote.watchAvailability(update)
        const cancel = () => {
          void remote.cancelWatchAvailability(id).catch(() => {})
        }
        if (signal.aborted) {
          cancel()
          signal.throwIfAborted()
        }
        signal.addEventListener('abort', cancel, { once: true })
      } else if (this.video.webkitShowPlaybackTargetPicker) {
        this.video.addEventListener(
          'webkitplaybacktargetavailabilitychanged',
          (event) => {
            const { availability } = event as Event & { availability: string }
            if (availability === 'available' || availability === 'not-available')
              update(availability === 'available')
          },
          { signal },
        )
      } else throw new Error('Receiver discovery unavailable.')
    } catch (error) {
      if (this.watch === watch) this.stop()
      throw error
    }
  }

  async prompt() {
    this.signal.throwIfAborted()
    if (this.pending) throw new Error('The receiver picker is already open.')
    this.pending = true
    try {
      if (typeof this.video.remote?.prompt === 'function') await this.video.remote.prompt()
      else if (this.video.webkitShowPlaybackTargetPicker)
        this.video.webkitShowPlaybackTargetPicker()
      else throw new Error('Receiver selection unavailable.')
      this.signal.throwIfAborted()
    } finally {
      this.pending = false
    }
  }
}

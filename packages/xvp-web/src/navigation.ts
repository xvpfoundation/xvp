import { SavedPoints, SkipMarkers, resume_position } from '../generated/xvp.js'
import { identifier, progress } from './progress'
import type { Bookmark, PlaybackMarker, PlayerNavigation } from './sdk'

type Timeline = { position: number; duration: number; state: string }

function validLabel(text: string) {
  if (typeof text !== 'string' || text.length > 256) throw new TypeError('Invalid bookmark label.')
  return text
}

function checkedIndex(index: number) {
  if (!Number.isInteger(index) || index < 0 || index >= 64)
    throw new RangeError('Invalid bookmark.')
  return index
}

export class Navigation implements PlayerNavigation {
  private intervals?: SkipMarkers
  private entries: readonly PlaybackMarker[] = []
  private points?: SavedPoints
  private pending?: AbortController
  private watching?: {
    observe: (state: string) => void
    cancel: () => void
    stop: () => void
  }

  constructor(
    private readonly timeline: () => Timeline,
    private readonly seek: (time: number) => void,
    private readonly wake: () => void,
  ) {}

  interrupt() {
    this.pending?.abort()
    this.pending = undefined
  }

  reset() {
    this.watching?.stop()
    this.interrupt()
    this.intervals?.free()
    this.intervals = undefined
    this.entries = []
    this.points?.free()
    this.points = undefined
  }

  setMarkers(markers: readonly PlaybackMarker[]) {
    const { duration } = this.timeline()
    if (!Array.isArray(markers) || markers.length > 32) throw new RangeError('Invalid marker list.')
    const index = new SkipMarkers()
    const next: PlaybackMarker[] = []
    try {
      for (const { kind, start, end } of markers) {
        if (
          (kind !== 'intro' && kind !== 'credits') ||
          !Number.isFinite(start) ||
          !Number.isFinite(end)
        )
          throw new TypeError('Invalid marker.')
        index.push(duration, start, end, kind === 'credits')
        next.push(Object.freeze({ kind, start, end }))
      }
    } catch (error) {
      index.free()
      throw new RangeError(String(error))
    }
    this.intervals?.free()
    this.intervals = index
    this.entries = next
    this.wake()
  }

  markerAt(time: number) {
    const index = this.intervals?.active(time)
    return index === undefined ? undefined : this.entries[index]
  }

  skipMarker() {
    const { position, duration } = this.timeline()
    const marker = this.markerAt(position)
    if (!marker || marker.end > duration) return false
    this.seek(marker.end)
    return true
  }

  get bookmarks(): readonly Bookmark[] {
    const list: Bookmark[] = []
    if (this.points) {
      for (let i = 0; i < 64; i++) {
        const position = this.points.position(i)
        if (position === undefined) break
        list.push({ position, label: this.points.label(i)! })
      }
    }
    return list
  }

  bookmark(label = '') {
    const { duration, position } = this.timeline()
    this.points ??= new SavedPoints()
    validLabel(label)
    try {
      const index = this.points.add(duration, position, label)
      this.interrupt()
      return index
    } catch (error) {
      throw new RangeError(String(error))
    }
  }

  removeBookmark(index: number) {
    this.timeline()
    if (!this.points?.remove(checkedIndex(index))) throw new RangeError('Missing bookmark.')
    this.interrupt()
  }

  goToBookmark(index: number) {
    const { duration } = this.timeline()
    const target = this.points?.position(checkedIndex(index))
    if (target === undefined || target >= duration) throw new RangeError('Missing bookmark.')
    this.seek(target)
  }

  private snapshot() {
    const { position, duration, state } = this.timeline()
    const at = resume_position(duration, duration, state === 'ended' ? duration : position)
    if (at === undefined) throw new RangeError('Invalid position.')
    return { position: at, duration, bookmarks: this.bookmarks }
  }

  async save(profile: string, media: string) {
    const snapshot = this.snapshot()
    this.interrupt()
    this.watching?.cancel()
    await progress(profile, media, snapshot)
  }

  observe(state: string) {
    this.watching?.observe(state)
  }

  autoSave(profile: string, media: string, onError: (error: unknown) => void) {
    identifier(profile)
    identifier(media)
    if (typeof onError !== 'function') throw new TypeError('Supply a progress error handler.')
    if (this.pending) throw new Error('Wait for the pending restore.')
    const initial = this.timeline()
    this.watching?.stop()
    const events = new AbortController()
    let writing: AbortController | undefined
    let timer: number | undefined
    let played = false
    let previous: string | undefined
    const cancel = () => {
      writing?.abort()
      writing = undefined
    }
    const checkpoint = () => {
      if (!played || events.signal.aborted) return
      let snapshot
      try {
        snapshot = this.snapshot()
      } catch {
        // A seek or decoder change can leave no settled position.
        return
      }
      cancel()
      const request = (writing = new AbortController())
      void progress(profile, media, snapshot, request.signal).then(
        () => {
          if (writing === request) writing = undefined
        },
        (error) => {
          if (writing !== request) return
          writing = undefined
          onError(error)
        },
      )
    }
    const observe = (state: string) => {
      if (state === previous) return
      previous = state
      if (state === 'playing') {
        played = true
        timer = window.setInterval(checkpoint, 15000)
      } else {
        clearInterval(timer)
        if (state === 'paused' || state === 'ended') checkpoint()
      }
    }
    const stop = () => {
      if (events.signal.aborted) return
      this.watching = undefined
      events.abort()
      clearInterval(timer)
      cancel()
    }
    document.addEventListener(
      'visibilitychange',
      () => {
        if (document.hidden) checkpoint()
      },
      { signal: events.signal },
    )
    // Both events can arrive for the same navigation. Don't abort a
    // visibility write just as the browser is about to freeze the page.
    window.addEventListener(
      'pagehide',
      () => {
        if (!writing) checkpoint()
      },
      { signal: events.signal },
    )
    this.watching = { observe, cancel, stop }
    observe(initial.state)
    return stop
  }

  async restore(profile: string, media: string) {
    if (this.watching) throw new Error('Stop automatic saves before restoring.')
    const original = this.timeline()
    if (original.state !== 'paused') throw new Error('Pause before restoring a title.')
    this.interrupt()
    const request = (this.pending = new AbortController())
    try {
      const record = await progress(profile, media, 'read', request.signal)
      request.signal.throwIfAborted()
      if (!record) return false
      const { state, duration, position } = this.timeline()
      if (state !== 'paused' || original.position !== position || original.duration !== duration)
        throw new DOMException('Playback changed.', 'AbortError')
      if (
        !Number.isFinite(record.duration) ||
        !Number.isFinite(record.position) ||
        !Array.isArray(record.bookmarks) ||
        record.bookmarks.length > 64
      )
        throw new TypeError('Invalid saved progress.')
      const target = resume_position(duration, record.duration, record.position)
      if (target === undefined) return false
      const points = new SavedPoints()
      try {
        for (const [i, entry] of record.bookmarks.entries()) {
          if (
            !Number.isFinite(entry.position) ||
            points.add(duration, entry.position, validLabel(entry.label)) !== i
          )
            throw new RangeError('Invalid saved bookmark.')
        }
      } catch (error) {
        points.free()
        throw new RangeError(String(error))
      }
      this.points?.free()
      this.points = points
      this.pending = undefined
      this.seek(target)
      return true
    } finally {
      if (this.pending === request) this.pending = undefined
    }
  }
}

export type Output = AudioContext | HTMLMediaElement
type Selectable = Output & {
  readonly sinkId: unknown
  setSinkId(id: string): Promise<void>
}

/** Bind protection to the selected output and current source. Never retain
 * a device directory, poll, request access or restore playback on reconnect. */
export class AudioRoute {
  private selected?: { target: Selectable; id: string; events: AbortController; scan?: () => void }
  private pending?: object
  lost = false

  constructor(private readonly pause: () => void) {}

  reset() {
    this.selected?.events.abort()
    this.selected = undefined
    this.pending = undefined
    this.lost = false
  }

  private loss() {
    this.reset()
    this.lost = true
    this.pause()
  }

  check(target: Output) {
    const route = this.selected
    if (route && !this.pending && (route.target !== target || route.target.sinkId !== route.id))
      this.loss()
  }

  get watching() {
    return Boolean(this.selected)
  }

  async select(target: Output, id: string, guard: boolean, current: () => Output | undefined) {
    if (typeof id !== 'string') throw new TypeError('Expected an audio output ID.')
    if (!('setSinkId' in target) || typeof target.setSinkId !== 'function')
      throw new Error('Audio output selection is unavailable.')
    const sink = target as Selectable
    const devices = navigator.mediaDevices
    if (
      guard &&
      (!('sinkId' in sink) ||
        (id
          ? !devices?.enumerateDevices || !('ondevicechange' in devices)
          : !('onsinkchange' in sink)))
    )
      throw new Error('Cannot monitor this output.')
    if (this.pending) throw new Error('An output change is pending.')
    const attempt = (this.pending = {})
    try {
      await sink.setSinkId(id)
      if (this.pending !== attempt || current() !== target)
        throw new DOMException('Audio output replaced.', 'AbortError')
    } catch (error) {
      if (this.pending === attempt) {
        this.pending = undefined
        this.check(target)
        this.selected?.scan?.()
      }
      throw error
    }
    this.reset()
    if (!guard) return
    const events = new AbortController()
    const { signal } = events
    this.selected = { target: sink, id, events }
    const changed = () => {
      if (!signal.aborted && !this.pending && sink.sinkId !== id) this.loss()
    }
    sink.addEventListener('sinkchange', changed, { signal })
    if (id) {
      // Only a specific device can be identified in the directory. Loss
      // of permission to see it also makes the route unverifiable.
      let running = false
      let again = false
      const scan = async () => {
        if (running) {
          again = true
          return
        }
        running = true
        do {
          again = false
          let present = false
          try {
            const list = await devices.enumerateDevices()
            present = list.some((d) => d.kind === 'audiooutput' && d.deviceId === id)
          } catch {
            // A protected route fails closed if enumeration becomes unavailable.
          }
          if (signal.aborted || this.pending) break
          if (!again && !present) this.loss()
        } while (again)
        running = false
      }
      this.selected.scan = scan
      devices.addEventListener('devicechange', scan, { signal })
    }
    changed()
  }
}

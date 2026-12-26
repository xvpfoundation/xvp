import type { ListenerOptions, Playback, PlayerEvents } from './sdk'

type Type = keyof PlayerEvents
type Listener = (event: never) => void

// Often enough for a clock and a seek bar.
const TIME_INTERVAL = 250

/** Turns the player's state into events. Costs nothing without a listener. */
export class Events {
  private readonly listeners = new Map<Type, Set<Listener>>()
  private last?: Playback
  private time = 0
  private told = -Infinity
  private looked = -Infinity
  private readonly parts = new Map<Type, readonly unknown[]>()

  get active() {
    return this.listeners.size > 0
  }
  /** When to look for the next `timeupdate`, also while the time stands still. */
  get due() {
    if (!this.active) return Infinity
    const next = this.told + TIME_INTERVAL
    return next > this.looked ? next : this.looked + TIME_INTERVAL
  }

  on<T extends Type>(
    type: T,
    listener: (event: PlayerEvents[T]) => void,
    { signal, once }: ListenerOptions = {},
  ) {
    if (typeof listener !== 'function') throw new TypeError('Expected a listener.')
    if (signal?.aborted) return () => {}
    let group = this.listeners.get(type)
    if (!group) this.listeners.set(type, (group = new Set()))
    const added = group
    const call = (event: PlayerEvents[T]) => {
      if (once) remove()
      listener(event)
    }
    const remove = () => {
      added.delete(call)
      signal?.removeEventListener('abort', remove)
      if (!added.size && this.listeners.get(type) === added) this.listeners.delete(type)
      if (!this.active) this.forget()
    }
    added.add(call)
    signal?.addEventListener('abort', remove, { once: true })
    return remove
  }

  emit<T extends Type>(type: T, event: PlayerEvents[T]) {
    // A listener added meanwhile waits for the next event.
    const listeners = Array.from(this.listeners.get(type) ?? [])
    for (const listener of listeners) {
      try {
        listener(event as never)
      } catch (error) {
        reportError(error)
      }
    }
  }

  /** Remember the current state. Only later changes are events. */
  begin(playback: Playback) {
    if (this.last) return
    this.last = playback
    this.time = playback.currentTime
  }

  /** Report what changed since the last call. */
  observe(playback: Playback, now = performance.now()) {
    const { last } = this
    this.last = playback
    this.looked = now
    if (!last) return
    const { state, currentTime, duration, activeCues, error } = playback
    const moved = state !== last.state
    if (duration !== last.duration) this.emit('durationchange', { duration })
    if (activeCues !== last.activeCues && (activeCues.length || last.activeCues.length))
      this.emit('cuechange', { cues: activeCues })
    if (currentTime !== this.time && (moved || now >= this.told + TIME_INTERVAL)) {
      this.time = currentTime
      this.told = now
      this.emit('timeupdate', { currentTime, duration })
    }
    if (moved) this.emit('statechange', { state, previous: last.state })
    if (moved && state === 'ended') this.emit('ended', { currentTime })
    // The next source can fail before the player reports another state.
    if (error && error !== last.error) this.emit('error', error)
  }

  /** Report a list once something about it has changed. The first look only remembers it. */
  compare<T extends Type>(type: T, parts: readonly unknown[], event: () => PlayerEvents[T]) {
    const last = this.parts.get(type)
    this.parts.set(type, parts)
    if (last && parts.some((part, i) => part !== last[i])) this.emit(type, event())
  }

  clear() {
    this.listeners.clear()
    this.forget()
  }

  private forget() {
    this.last = undefined
    this.parts.clear()
  }
}

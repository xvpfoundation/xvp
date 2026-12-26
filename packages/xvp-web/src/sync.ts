import { SyncClock } from '../generated/xvp.js'
import type { PlaybackSync, SyncFollower, SyncSample } from './sdk'

type State = Omit<SyncSample, 'session' | 'sequence'> & { stable: boolean }

function check(session: string) {
  if (typeof session !== 'string' || !/^[a-zA-Z0-9_-]{1,128}$/.test(session))
    throw new RangeError('Choose a unique session ID with letters, digits, _ or -.')
}

/** No connection or timer. The application owns delivery and authorization.
 * A new role invalidates old callbacks even if they refer to the same URL. */
export class Synchronization implements PlaybackSync {
  private leader?: symbol
  private follower?: SyncClock
  constructor(
    private readonly state: () => State | undefined,
    private readonly commit: (playing: boolean, rate: number, target?: number) => void,
    private readonly cancelJoin: () => void,
  ) {}

  get active() {
    return !!(this.leader || this.follower)
  }

  interrupt() {
    if (!this.follower) return
    this.cancelJoin()
    this.follower.free()
    this.follower = undefined
  }

  reset() {
    this.interrupt()
    this.leader = undefined
  }

  private begin(session: string) {
    check(session)
    if (!this.state()?.stable) throw new Error('Wait for a managed file without section repeat.')
    this.reset()
  }

  lead(session: string) {
    this.begin(session)
    const key = (this.leader = Symbol())
    let sequence = 0
    return () => {
      if (key !== this.leader || sequence === 0xffffffff) return null
      const state = this.state()
      if (!state?.stable) return null
      const { duration, position, rate, playing } = state
      return { session, sequence: ++sequence, duration, position, rate, playing }
    }
  }

  follow(session: string): SyncFollower {
    this.begin(session)
    const clock = (this.follower = new SyncClock())
    return {
      stop: () => {
        if (clock === this.follower) this.interrupt()
      },
      apply: (sample, age) => {
        if (!sample || clock !== this.follower) return null
        const { session: id, sequence, duration, position, rate, playing } = sample
        if (
          id !== session ||
          !Number.isInteger(sequence) ||
          sequence < 1 ||
          sequence > 0xffffffff ||
          typeof playing !== 'boolean' ||
          ![duration, position, rate, age].every(Number.isFinite)
        )
          return null
        const local = this.state()
        if (!local || clock !== this.follower) return null
        const correction = clock.accept(
          sequence,
          playing,
          new Float64Array([
            duration,
            position,
            rate,
            age,
            local.duration,
            local.position,
            performance.now() / 1000,
          ]),
        )
        if (!correction) return null
        const [drift, target, play] = correction
        this.commit(Boolean(play), rate, target! >= 0 ? target : undefined)
        return { drift: drift!, seek: target! >= 0 }
      },
    }
  }
}

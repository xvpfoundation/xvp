import { QualityMeter } from '../generated/xvp.js'
import type { QualityEvent, QualityReport, State } from './sdk'

/** One monotonic time origin per accepted source. A source may survive
 * multiple connection attempts, seeks and output changes. */
export class Quality {
  private meter?: QualityMeter
  private start = 0
  private last?: QualityEvent['kind']
  private closed?: QualityReport
  /** Pictures that came too late, and how many of them the player has counted last. */
  private dropped = 0
  private counted = 0
  private bandwidth?: number

  constructor(private readonly player: () => { dropped: number; bandwidth?: number } | undefined) {}

  open() {
    this.dropped = this.counted = 0
    this.bandwidth = undefined
    this.meter?.free()
    this.meter = new QualityMeter()
    this.start = performance.now()
    this.last = 'open'
    this.meter.record(0, 'open')
  }

  observe(state: State) {
    if (state !== 'idle' && state !== 'loading' && state !== this.last) this.record(state)
  }

  record(kind: QualityEvent['kind']) {
    this.last = kind
    this.measure()
    this.meter?.record(performance.now() - this.start, kind)
  }

  private measure() {
    const player = this.player()
    if (!player) return
    const { dropped } = player
    // The player counts from zero again after it has connected again or changed its output.
    this.dropped += dropped < this.counted ? dropped : dropped - this.counted
    this.counted = dropped
    this.bandwidth = player.bandwidth ?? this.bandwidth
  }

  report(): QualityReport | undefined {
    const meter = this.meter
    if (!meter) return this.closed
    this.measure()
    const now = performance.now() - this.start
    return Object.freeze({
      readyMs: meter.ready_ms(),
      startupMs: meter.startup_ms(),
      seeks: meter.seeks(),
      stalls: meter.stalls(),
      stalledMs: meter.stalled_ms(now),
      playedMs: meter.played_ms(now),
      droppedFrames: this.dropped,
      bandwidth: this.bandwidth,
      discardedEvents: meter.discarded(),
      events: Object.freeze(meter.events().map(([atMs, kind]) => Object.freeze({ atMs, kind }))),
    })
  }

  close() {
    this.record('closed')
    this.closed = this.report()
    this.meter?.free()
    this.meter = undefined
  }
}

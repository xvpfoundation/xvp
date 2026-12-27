import { Worker } from './worker'

const PERIOD = 16

/** Ticks at the pace of a display, also in a page that is hidden or scrolled away. */
export class Ticker {
  private readonly worker = new Worker(new URL('./timer-worker.ts', import.meta.url), {
    type: 'module',
  })
  private next?: () => void
  private running = false
  private last = -Infinity
  /** In case the worker does not load. These ticks are late in a hidden page. */
  private spare?: number

  constructor() {
    this.worker.onmessage = this.tick
    this.worker.onerror = (event) => {
      event.preventDefault()
      this.spare ??= window.setInterval(this.tick, PERIOD)
    }
  }

  /** Run something once, at the next tick. Returns what cancels it. */
  after(run: () => void) {
    this.next = run
    if (!this.running) {
      this.running = true
      this.worker.postMessage(PERIOD)
    }
    return () => (this.next = undefined)
  }

  private readonly tick = () => {
    const run = this.next
    if (!run) {
      this.running = false
      this.worker.postMessage(0)
      return
    }
    // Ticks wait in line behind a busy page. One of them is enough.
    const now = performance.now()
    if (now - this.last < PERIOD / 2) return
    this.last = now
    this.next = undefined
    run()
  }

  close() {
    this.next = undefined
    clearInterval(this.spare)
    this.worker.terminate()
  }
}

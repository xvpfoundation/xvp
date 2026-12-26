/** Milliseconds until a silent worker is given up. */
const SILENCE = 20_000

/** Notices a worker that no longer answers. The system can take one away without a word,
 * and its module may never arrive. */
export class Watchdog {
  private timer?: number

  constructor(private readonly giveUp: () => void) {}

  /** Start to wait again, if the worker still owes some answers. */
  expect(answers: number) {
    clearTimeout(this.timer)
    if (answers) this.timer = window.setTimeout(this.giveUp, SILENCE)
  }
}

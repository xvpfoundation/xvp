/**
 * Abort when any of these signals does. WebKit can collect a combined signal
 * that only a pending request holds, and then nothing ever stops the request.
 * A listener keeps the signal for as long as one of its sources can abort.
 * A caller may have no signal, so undefined counts as one that never aborts.
 */
export function anySignal(signals: (AbortSignal | undefined)[]) {
  // oxlint-disable-next-line no-restricted-properties
  const signal = AbortSignal.any(signals.filter((one) => one !== undefined))
  signal.addEventListener('abort', () => {}, { once: true })
  return signal
}

/**
 * Do a task with a signal that follows another one until the task is over. A browser
 * keeps everything that listens to a signal. For one that outlives thousands of
 * requests that adds up.
 */
export async function following<T>(
  signal: AbortSignal,
  task: (own: AbortSignal) => Promise<T>,
): Promise<T> {
  signal.throwIfAborted()
  const own = new AbortController()
  const abort = () => own.abort(signal.reason)
  signal.addEventListener('abort', abort, { once: true })
  try {
    return await task(own.signal)
  } finally {
    signal.removeEventListener('abort', abort)
  }
}

/**
 * A deadline for silence. A large response on a slow link takes as long as it
 * needs, but the server has to keep sending.
 */
export class Silence {
  private readonly stop = new AbortController()
  private readonly limit: number
  private timer: ReturnType<typeof setTimeout> | undefined
  private last = 0

  constructor(limit = 15000) {
    this.limit = limit
    this.heard()
  }

  get signal() {
    return this.stop.signal
  }

  /** Start waiting again. Blocks arrive too often to set a timer for each. */
  heard() {
    this.last = performance.now()
    this.timer ??= setTimeout(this.check, this.limit)
  }

  /** Stop waiting, because the response ended or nobody reads it now. */
  rest() {
    clearTimeout(this.timer)
    this.timer = undefined
  }

  private readonly check = () => {
    const left = this.last + this.limit - performance.now()
    if (left > 0) this.timer = setTimeout(this.check, left)
    else this.stop.abort(new DOMException('The server stopped sending.', 'TimeoutError'))
  }
}

/** Settle with a task, or reject as soon as a signal aborts. The task itself
 * may go on, so give it the signal too if it can stop. */
export async function abortable<T>(task: T | PromiseLike<T>, signal: AbortSignal): Promise<T> {
  signal.throwIfAborted()
  const { promise, reject } = Promise.withResolvers<never>()
  const abort = () => reject(signal.reason)
  signal.addEventListener('abort', abort, { once: true })
  try {
    return await Promise.race([task, promise])
  } finally {
    signal.removeEventListener('abort', abort)
  }
}

import type { Download as Plan } from '../generated/downloads.js'
import { playbackError, XvpError, type ErrorCode } from './errors'
import type { Folder } from './folder'
import { mediaRequest, Refusal, type RequestPolicy } from './requests'
import { retryAfter } from './response'
import { anySignal, Silence } from './signals'

/** How often to tell how far it is, in milliseconds. */
const REPORT = 250

export type Progress = { bytes: number; total?: number; fraction: number }

/** A request that is on its way. */
type Flight = { arrived: number; policy?: RequestPolicy }

const damaged = () => new XvpError('media', 'The server sent something else.')
const full = () => new XvpError('space', 'There is not enough space for this download.')

/** Carries out what the plan of a download asks for, until everything is on the disk. It
 * decides nothing about the media. */
export class Transfer {
  private readonly stop = new AbortController()
  private readonly flights = new Map<Flight, Promise<void>>()
  /** What has to be over before the plan goes on. */
  private chore?: Promise<void>
  private failure?: Error
  private woken = false
  private resume?: () => void
  /** Whether somebody looked if there is room for everything. */
  private looked = false

  constructor(
    private readonly plan: Plan,
    private readonly folder: Folder,
    /** What requests may do. There are as many as may run at the same time. */
    private readonly policies: (RequestPolicy | undefined)[],
    /** Finds out which formats the browser plays, one or zero for each. */
    private readonly ask: (formats: string[]) => Promise<Uint8Array>,
    private readonly tell: (progress: Progress) => void,
  ) {}

  /** Rejects with an XvpError if the download cannot go on. */
  async run(signal: AbortSignal) {
    const timer = setInterval(() => this.report(), REPORT)
    signal.addEventListener('abort', this.wake)
    try {
      for (;;) {
        signal.throwIfAborted()
        const busy = !this.policies.length
        const more = !busy && this.plan.next(performance.now(), this)
        await this.chore
        this.chore = undefined
        if (this.failure) throw this.failure
        if (more) continue
        if (this.plan.is_complete()) return
        await this.rest(busy ? undefined : this.plan.due())
      }
    } catch (error) {
      signal.throwIfAborted()
      throw reason(error)
    } finally {
      clearInterval(timer)
      signal.removeEventListener('abort', this.wake)
      this.stop.abort()
      await Promise.all(this.flights.values())
      this.report()
    }
  }

  private readonly wake = () => {
    this.woken = true
    this.resume?.()
  }

  /** Wait until a request is over, or until a time. */
  private async rest(until?: number) {
    const { promise, resolve } = Promise.withResolvers<void>()
    this.resume = resolve
    const timer = until && setTimeout(resolve, until - performance.now())
    if (!this.woken) await promise
    clearTimeout(timer)
    this.woken = false
  }

  /** Bytes that are here of files that are not complete. */
  private get arriving() {
    let bytes = 0
    for (const { arrived } of this.flights.keys()) bytes += arrived
    return bytes
  }

  private report() {
    const progress = this.plan.progress(this.arriving)
    const { bytes, total, exact, fraction } = progress
    progress.free()
    this.tell({ bytes, total, fraction })
    if (!exact || this.looked || this.stop.signal.aborted) return
    this.looked = true
    void this.checkRoom()
  }

  /** A film that is too large is better refused now than after gigabytes. */
  private async checkRoom() {
    const { quota, usage = 0 } = await navigator.storage.estimate()
    if (quota === undefined || this.stop.signal.aborted) return
    if (this.plan.fits(this.arriving, quota - usage)) return
    this.failure = full()
    this.wake()
  }

  // Everything below is called by the plan.

  read(name: string, address: string, first: number | undefined, limit: number) {
    this.fly(name, async (flight) => {
      const blocks: Uint8Array<ArrayBuffer>[] = []
      const { url, total } = await this.load(flight, address, first, limit, true, (block) => {
        blocks.push(block)
      })
      const body = new Uint8Array(await new Blob(blocks).arrayBuffer())
      return () => this.plan.received(name, body, url, total)
    })
  }

  store(name: string, address: string, first: number | undefined, length: number | undefined) {
    this.fly(name, async (flight) => {
      const draft = await this.folder.draft(name)
      try {
        const { total } = await this.load(flight, address, first, length, false, (block) =>
          draft.write(block),
        )
        await draft.finish()
        return () => this.plan.stored(name, draft.length, total)
      } finally {
        draft.close()
      }
    })
  }

  write(name: string, body: Uint8Array) {
    this.chore = this.folder.write(name, body)
  }

  remove(name: string) {
    this.chore = this.folder.remove(name)
  }

  inspect(formats: string[]) {
    this.chore = this.ask(formats).then((answers) => this.plan.inspected(answers))
  }

  fail(code: ErrorCode, message: string, status?: number, wait?: number) {
    this.failure = new XvpError(code, message, { status, retryAfter: wait })
  }

  /** Do one request and tell the plan how it went, unless the download stopped. */
  private fly(name: string, task: (flight: Flight) => Promise<() => void>) {
    const flight: Flight = { arrived: 0, policy: this.policies.pop() }
    const over = task(flight)
      .catch((error: unknown) => () => this.lose(name, error))
      .then((report) => {
        this.flights.delete(flight)
        this.policies.push(flight.policy)
        if (!this.stop.signal.aborted) report()
        this.wake()
      })
    this.flights.set(flight, over)
  }

  private lose(name: string, error: unknown) {
    const now = performance.now()
    if (error instanceof Refusal) this.plan.refused(name, now)
    else if (error instanceof XvpError && error.code === 'media') this.plan.damaged(name, now)
    else if (error instanceof XvpError)
      this.plan.failed(name, error.status, error.retryAfter, false, now)
    else if (error instanceof DOMException && error.name === 'TimeoutError')
      this.plan.failed(name, undefined, undefined, true, now)
    // This is how a request ends without an answer.
    else if (error instanceof TypeError) this.plan.failed(name, undefined, undefined, false, now)
    else this.failure = reason(error)
  }

  /** Load something block by block. `loose` takes less than was asked for, if that is all, and
   * the start of an answer without ranges. */
  private async load(
    flight: Flight,
    address: string,
    first: number | undefined,
    length: number | undefined,
    loose: boolean,
    take: (block: Uint8Array<ArrayBuffer>) => void,
  ) {
    const { policy } = flight
    const silence = new Silence(policy?.timeoutMs)
    const signal = anySignal([this.stop.signal, silence.signal])
    const ranged = first !== undefined
    const range = ranged ? `bytes=${first}-${first + length! - 1}` : undefined
    // Whoever watches something meanwhile comes first.
    const init = { signal, credentials: 'omit', cache: 'no-store', priority: 'low' } as const
    try {
      const response = await mediaRequest(address, policy, init, range)()
      const { status, ok, headers, body } = response
      const reader = body?.getReader()
      try {
        if (!ok) {
          const message = `The server refused a request (HTTP ${status}).`
          throw new XvpError('http', message, { status, retryAfter: retryAfter(response) })
        }
        const place = /^bytes (\d+)-\d+\/(\d+)$/.exec(headers.get('Content-Range') ?? '')
        const partial = ranged && status === 206
        if ((!partial && (ranged ? !loose : status !== 200)) || (place && +place[1]! !== first))
          throw damaged()
        while (reader && !(loose && flight.arrived >= length!)) {
          const { done, value } = await reader.read()
          if (done) break
          silence.heard()
          flight.arrived += value.length
          if (!loose && length !== undefined && flight.arrived > length) throw damaged()
          take(value)
        }
        if (!loose && length !== undefined && flight.arrived < length) throw damaged()
        const total = place
          ? +place[2]!
          : partial && loose
            ? await size(address, policy, signal)
            : undefined
        return { url: policy?.proxy || !response.url ? address : response.url, total }
      } finally {
        await reader?.cancel().catch(() => {})
      }
    } finally {
      silence.rest()
    }
  }
}

/** How long a file is whose server hides that in its ranges. */
async function size(address: string, policy: RequestPolicy | undefined, signal: AbortSignal) {
  const init = { signal, method: 'HEAD', credentials: 'omit', cache: 'no-store' } as const
  const { ok, headers } = await mediaRequest(address, policy, init)()
  return (ok && Number(headers.get('Content-Length'))) || undefined
}

/** Why a download cannot go on. */
export function reason(error: unknown) {
  const lacksRoom = error instanceof DOMException && error.name === 'QuotaExceededError'
  return lacksRoom ? full() : playbackError(error)
}

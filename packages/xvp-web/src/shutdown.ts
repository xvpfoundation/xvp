import type { ShutdownReport } from './sdk'

// Abort dispatch runs synchronously. An opaque reason joins all of one
// player's cancellation paths, including AbortSignal.any(), without giving
// a host callback access to a player or another player's workers.
const closing = new WeakMap<object, Shutdown>()

export function awaitRelease(reason: unknown, task: Promise<void>) {
  const owner = reason && typeof reason === 'object' && closing.get(reason)
  if (owner instanceof Shutdown) owner.pending.push(task)
  else void task.catch(() => {})
}

// A software reader may already have transferred a refill when a seek or
// replacement aborts its pull. Drain both messages so the page can close
// every VideoFrame. One reader per player may retire until acknowledgement,
// the next retirement, shutdown or the 150 ms deadline.
const seeking = new WeakMap<object, VideoRetirement>()

/** Whether this abort is a seek within the same source, not a replacement. */
export function superseded(reason: unknown) {
  return !!reason && typeof reason === 'object' && seeking.has(reason)
}
export class VideoRetirement {
  private finish?: () => void

  replace(dispose: (reason: DOMException) => void) {
    this.close()
    const reason = new DOMException('Seek superseded.', 'AbortError')
    seeking.set(reason, this)
    try {
      dispose(reason)
    } finally {
      seeking.delete(reason)
    }
  }

  close() {
    this.finish?.()
  }

  drain(worker: Worker) {
    this.close()
    this.finish = drainWorker(worker, 150, true, () => {
      this.finish = undefined
    })
  }
}

// A transferred message can already be in the page's dispatch queue when
// terminate() runs. Keep no references to the retired player in its handler.
function discardPictures({ data }: MessageEvent) {
  if (typeof VideoFrame === 'undefined' || !(data?.value instanceof VideoFrame)) return
  data.value.close()
  for (const frame of data.extra ?? []) frame.close()
}

function terminate(worker: Worker, pictures: boolean) {
  worker.onmessage = pictures ? discardPictures : null
  worker.onerror = worker.onmessageerror = null
  worker.terminate()
}

// A frame sent before acknowledgement still belongs to the receiver.
// An error, deadline or superseding operation forces termination once.
function drainWorker(
  worker: Worker,
  timeout: number,
  pictures: boolean,
  done: (acknowledged: boolean) => void,
) {
  let settled = false
  const finish = (acknowledged = false) => {
    if (settled) return
    settled = true
    clearTimeout(timer)
    terminate(worker, pictures)
    done(acknowledged)
  }
  const timer = window.setTimeout(finish, timeout)
  worker.onmessage = (event) => {
    if (event.data === 'stopped') finish(true)
    else discardPictures(event)
  }
  worker.onerror = (event) => {
    event.preventDefault()
    finish()
  }
  worker.onmessageerror = () => finish()
  try {
    worker.postMessage('shutdown')
  } catch {
    finish()
  }
  return settled ? undefined : finish
}

export function stopWorker(
  worker: Worker,
  reason: unknown,
  pendingPicture = false,
  pictures = pendingPicture,
) {
  if (pendingPicture && reason && typeof reason === 'object') {
    const retiring = seeking.get(reason)
    if (retiring) return retiring.drain(worker)
  }
  const owner = reason && typeof reason === 'object' && closing.get(reason)
  if (!(owner instanceof Shutdown)) return terminate(worker, pictures)
  if (!owner.graceful) {
    owner.forced++
    return terminate(worker, pictures)
  }
  owner.pending.push(
    new Promise<void>((resolve) => {
      drainWorker(worker, 1500, pictures, (acknowledged) => {
        if (acknowledged) owner.acknowledged++
        else owner.forced++
        resolve()
      })
    }),
  )
}

export class Shutdown {
  readonly reason = new DOMException('Player closed.', 'AbortError')
  readonly pending: Promise<void>[] = []
  acknowledged = 0
  forced = 0
  private resolve!: (value: ShutdownReport) => void
  private reject!: (reason: Error) => void
  readonly done = new Promise<ShutdownReport>((resolve, reject) => {
    this.resolve = resolve
    this.reject = reject
  })

  constructor(readonly graceful: boolean) {
    closing.set(this.reason, this)
  }

  finish() {
    closing.delete(this.reason)
    const timer = window.setTimeout(() => {
      this.reject(new DOMException('Timed out closing player resources.', 'TimeoutError'))
    }, 3000)
    void Promise.allSettled(this.pending.splice(0)).then((results) => {
      clearTimeout(timer)
      if (results.some((result) => result.status === 'rejected'))
        this.reject(new Error('Could not close all player resources.'))
      else this.resolve({ acknowledgedWorkers: this.acknowledged, forcedWorkers: this.forced })
    })
  }
}

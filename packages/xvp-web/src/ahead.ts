import { EngineHost, key, type Parts } from './engine-host'
import { inspect, type Media } from './media'
import { MediaOutput } from './media-source'
import { placed, type Item } from './queue'
import { resolveFile, type Source } from './source'
import { anySignal } from './signals'

/** How long before the end of a title the next one gets ready, in seconds. */
export const SOON = 20
/** How long that may take, in milliseconds. */
const PATIENCE = 15_000
/** A signed address can expire, and nobody knows whether the viewer comes back. */
const FRESH = 60_000

/** A file whose start and description are here. */
export type ReadyFile = { source: Source; media: Media }
/** What the first picture of a title needs. */
export type Ready = { file?: ReadyFile; parts?: Parts }

/** Loads what the first pictures of a stream need, without an element that plays it. The
 * engine chooses the same quality for it as when the stream opens. */
class Rehearsal extends EngineHost {
  private readonly found: Parts = new Map()
  private outstanding = 0
  private readonly here = new Set<number>()

  override outputs(video?: string, audio?: string) {
    this.outstanding = [video, audio].filter((mime) => mime !== undefined).length
  }

  override timeline(_start: number, _end: number, live: boolean) {
    // A playlist from now does not tell what is live later.
    if (live) this.settle(new Error('Live streams cannot get ready.'))
  }

  override give(track: number, _mime: string, _setup: number | undefined, media: number) {
    const whole = Promise.resolve(this.arriving.get(media)?.whole())
    whole.then(
      () => {
        this.here.add(track)
        if (this.here.size === this.outstanding) this.settle(undefined)
      },
      () => {},
    )
  }

  protected override async part(...[source, load, took]: Parameters<EngineHost['part']>) {
    const part = { ...(await load()), took: took() }
    this.found.set(key(source), part)
    return part
  }

  /** Resolves once the first piece of each output is here. */
  async collect(address: string) {
    await this.play(address).catch((error) => {
      if (error) throw error
    })
    return this.found
  }

  protected override enqueue() {}
  protected override together() {}
}

async function readyFile(item: Item, address: string | Blob, signal: AbortSignal) {
  const source = await resolveFile(address, signal, item.policy)
  try {
    const forceSoftware = !!(item.software || item.toneMapping)
    return { source, media: await inspect(source, signal, { forceSoftware }) }
  } catch (error) {
    if ('cache' in source) source.cache.close()
    throw error
  }
}

async function readyStream(item: Item, address: string, signal: AbortSignal) {
  const video = document.createElement('video')
  const over = new AbortController()
  const nothing = () => {}
  const output = new MediaOutput(
    video,
    anySignal([signal, over.signal]),
    nothing,
    nothing,
    undefined,
    item.policy,
    item.protocol === 'dash',
    item.adaptive,
  )
  try {
    return await new Rehearsal(output, video, item.adaptive).collect(address)
  } finally {
    over.abort()
  }
}

/** The start of the next title in a queue, loaded while the last seconds of this one play. One
 * at a time, so that it costs little memory. */
export class Ahead {
  /** The item that was looked at last, also if it cannot get ready. */
  private item?: Item
  /** Where the download of the item was. */
  private place?: string
  private stop = new AbortController()
  private ready?: Ready

  prepare(next: Item) {
    if (this.holds(next)) return
    this.drop()
    this.item = next
    this.place = place(next)
    const item = placed(next)
    const { source, protocol } = item
    // The browser loads some of them by itself. Others belong to the page, or their servers
    // count who watches.
    if (item.browserFile || item.endpoints || item.adaptive?.analytics) return
    const address = source instanceof URL ? source.href : source
    const file = protocol === 'file'
    if (file ? typeof address !== 'string' && !(address instanceof Blob) : !isStream(protocol))
      return
    const { signal } = (this.stop = new AbortController())
    const lasting = anySignal([signal, AbortSignal.timeout(PATIENCE)])
    const keep = (ready: Ready) => {
      if (signal.aborted) return release(ready)
      this.ready = ready
      const timer = setTimeout(() => this.drop(), FRESH)
      signal.addEventListener('abort', () => clearTimeout(timer), { once: true })
    }
    const loading = file
      ? readyFile(item, address as string | Blob, lasting).then((found) => keep({ file: found }))
      : readyStream(item, address as string, lasting).then((parts) => keep({ parts }))
    // What is wrong shows when the title has its turn.
    loading.catch(() => {})
  }

  /** Whether this is for the item, from where its media is now. */
  private holds(item: Item) {
    return item === this.item && place(item) === this.place
  }

  /** What is here of a title that opens now. */
  take(item: Item) {
    const ready = this.holds(item) ? this.ready : undefined
    if (ready) this.ready = undefined
    this.drop()
    return ready
  }

  drop() {
    this.stop.abort()
    this.item = undefined
    if (this.ready) release(this.ready)
    this.ready = undefined
  }
}

/** Tells the disk from the server, also where the address is the same. */
function place({ stored }: Item) {
  const { url, protocol } = stored?.place() ?? {}
  return url && [protocol, url.href].join(' ')
}

const isStream = (protocol: Item['protocol']) => protocol === 'hls' || protocol === 'dash'

function release({ file }: Ready) {
  if (!file) return
  file.media.plan.free()
  if ('cache' in file.source) file.source.cache.close()
}

import type { AnalyticsOptions } from './sdk'

/** What the engine knows about a request before sending it. */
export type Note = {
  /** Object type: v, a, i for initialization, m for manifest, k for key, c for text. */
  object: string
  bitrate?: number
  seconds?: number
  top?: number
  /** Bits per second that the connection should carry. */
  speed?: number
}

/** The state of playback when a request goes out. */
export type Conditions = {
  live?: boolean
  rate: number
  /** Milliseconds of media ahead of the playhead. */
  ahead?: number
  starting: boolean
  starved: boolean
  /** Bits per second. */
  throughput: number
}

const GROUPS: Record<string, readonly string[]> = {
  'CMCD-Request': ['bl', 'dl', 'mtp', 'su'],
  'CMCD-Object': ['br', 'd', 'ot', 'tb'],
  'CMCD-Status': ['bs'],
  'CMCD-Session': ['cid', 'pr', 'sf', 'sid', 'st'],
}

const hundreds = (value: number) => Math.round(value / 100) * 100

/** An address without the data of an earlier request. A playlist reloads from
 * the address that answered, and its identity must not change every time. */
export function withoutData(address: string) {
  if (!address.includes('CMCD=')) return address
  const url = new URL(address)
  const pairs = url.search.slice(1).split('&')
  url.search = pairs.filter((pair) => !pair.startsWith('CMCD=')).join('&')
  return url.href
}

/** Common Media Client Data, CTA-5004. Every value is optional by design. */
export class ClientData {
  private readonly session: string

  constructor(
    private readonly options: AnalyticsOptions,
    private readonly format: 'h' | 'd',
  ) {
    this.session = options.sessionId ?? crypto.randomUUID()
  }

  private values({ object, bitrate, seconds, top }: Note, now: Conditions) {
    const media = object === 'v' || object === 'a'
    const { ahead } = now
    // By name, as the standard asks for.
    const values: Record<string, string | number | boolean | undefined> = {
      bl: media && ahead !== undefined ? hundreds(ahead) : undefined,
      br: media && bitrate ? Math.round(bitrate / 1000) : undefined,
      bs: now.starved,
      cid: this.options.contentId,
      d: media && seconds ? Math.round(seconds * 1000) : undefined,
      dl: media && ahead !== undefined ? hundreds(ahead / now.rate) : undefined,
      mtp: now.throughput ? hundreds(now.throughput / 1000) : undefined,
      ot: object,
      pr: now.rate === 1 ? undefined : now.rate,
      sf: this.format,
      sid: this.session,
      st: now.live === undefined ? undefined : now.live ? 'l' : 'v',
      su: now.starting,
      tb: media && top ? Math.round(top / 1000) : undefined,
    }
    return values
  }

  private pairs(note: Note, now: Conditions) {
    // Tokens stay bare. Only the two free-form identifiers are strings.
    return Object.entries(this.values(note, now)).flatMap(([key, value]) => {
      if (value === undefined || value === false) return []
      if (value === true) return [[key, key]]
      return [[key, `${key}=${key === 'cid' || key === 'sid' ? JSON.stringify(value) : value}`]]
    }) as [string, string][]
  }

  /** The address and headers for one request. */
  apply(address: string, note: Note, now: Conditions): [string, Record<string, string>?] {
    const pairs = this.pairs(note, now)
    if (this.options.headers) {
      const headers: Record<string, string> = {}
      for (const [name, keys] of Object.entries(GROUPS)) {
        const group = pairs.filter(([key]) => keys.includes(key)).map(([, pair]) => pair)
        if (group.length) headers[name] = group.join(',')
      }
      return [address, headers]
    }
    const data = encodeURIComponent(pairs.map(([, pair]) => pair).join(','))
    const url = new URL(withoutData(address))
    // Keep the existing query byte for byte. It can carry a signature.
    url.search += (url.search ? '&' : '') + 'CMCD=' + data
    return [url.href]
  }
}

import { mediaRequest, type RequestPolicy } from './requests'
import { parse_playlist, protocol_for } from '../generated/xvp.js'
import { mediaURL, readBody } from './source'
import type { Protocol } from './streams'
import { anySignal } from './signals'

export type Entry = { url: URL; label: string; protocol?: Protocol }

export function protocolFor(url: URL) {
  return protocol_for(url.pathname)
}

export async function readPlaylist(
  url: URL,
  signal: AbortSignal,
  policy?: RequestPolicy,
): Promise<Entry[]> {
  const response = await mediaRequest(url.href, policy, {
    signal: anySignal([signal, AbortSignal.timeout(policy?.timeoutMs ?? 15000)]),
  })()
  const parts = await readBody(response, 'playlist')
  const text = await new Blob(parts).text()
  signal.throwIfAborted()
  const base = mediaURL(policy?.proxy ? url.href : response.url)
  const references = parse_playlist(text)
  if (!references) return [{ url: base, protocol: 'hls', label: base.host }]
  const entries: Entry[] = []
  for (let i = 0; i < references.length; i += 2) {
    const line = references[i]!
    const label = references[i + 1]
    let item: URL
    try {
      item = mediaURL(new URL(line, base).href)
    } catch {
      continue
    }
    const protocol = protocolFor(item)
    if (protocol === 'playlist' || item.href === base.href) continue
    entries.push({
      url: item,
      protocol,
      label: label || 'Item ' + (entries.length + 1) + ' · ' + item.host,
    })
  }
  if (!entries.length) throw new Error('No playable HTTP or HTTPS entries in this playlist.')
  return entries
}

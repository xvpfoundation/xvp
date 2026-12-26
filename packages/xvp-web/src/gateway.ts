import { XvpError } from './errors'
import { adaptivePolicy, type Item } from './queue'
import { isSecure, requestPolicy } from './requests'
import type { GatewayFeed, MediaGateway } from './sdk'
import { abortable } from './signals'
import { mediaURL } from './source'

export function gatewayFeed(feed: GatewayFeed, gateway: MediaGateway, timeoutMs: number) {
  if (
    !feed ||
    !['rtsp', 'rtp', 'udp-multicast', 'srt', 'rist'].includes(feed.transport) ||
    typeof feed.id !== 'string' ||
    !/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,127}$/.test(feed.id) ||
    typeof gateway !== 'function'
  )
    throw new TypeError('Expected a supported gateway transport and an opaque feed ID.')
  if (!Number.isSafeInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 60000)
    throw new RangeError('Gateway deadline must be 1–60000 ms.')
  return { transport: feed.transport, id: feed.id }
}

// Resolve once per source. Reconnects stay on the host-approved output.
// A slow host must not hold up replacement or leak a late endpoint.
export async function resolveFeed(
  feed: GatewayFeed,
  gateway: MediaGateway,
  timeoutMs: number,
  request: AbortController,
): Promise<Item> {
  const { signal } = request
  signal.throwIfAborted()
  const timer = window.setTimeout(
    () => request.abort(new DOMException('Gateway setup timed out.', 'TimeoutError')),
    timeoutMs,
  )
  try {
    const route = await abortable(gateway(feed, signal), signal)
    signal.throwIfAborted()
    if (!route || !['ts', 'ts-wasm', 'hls', 'dash'].includes(route.protocol)) throw new TypeError()
    const source = mediaURL(String(route.url))
    if (!isSecure(source)) throw new TypeError()
    return {
      source,
      protocol: route.protocol,
      label: '',
      policy: requestPolicy(source, {
        ...route.requests,
        allowedOrigins: route.requests?.allowedOrigins ?? [],
      }),
      adaptive: adaptivePolicy(route.adaptive),
    }
  } catch {
    signal.throwIfAborted()
    throw new XvpError('network', 'The gateway could not provide a playable endpoint.')
  } finally {
    clearTimeout(timer)
  }
}

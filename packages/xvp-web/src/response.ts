import type { ByteRead, ResponseBody } from '../generated/xvp.js'

/**
 * Return a block's memory now instead of at the next garbage collection. A
 * worker collects rarely, so the blocks it had copied piled up across seeks.
 */
export function discard(bytes: Uint8Array) {
  const buffer = bytes.buffer as ArrayBufferLike & { transfer?: (length: number) => unknown }
  if (bytes.byteLength && bytes.byteLength === buffer.byteLength) buffer.transfer?.(0)
}

/** How many seconds a server wants to be left alone, if it says so. */
export function retryAfter({ headers }: Response) {
  const value = headers.get('Retry-After')
  if (value === null) return undefined
  const seconds = /^\s*\d+\s*$/.test(value)
    ? Number(value)
    : (Date.parse(value) - Date.now()) / 1000
  // Whatever it says, it does not want to be asked again right away.
  return Number.isFinite(seconds) ? Math.max(seconds, 1) : 60
}

// Coalesce small chunks so a fragmented response cannot retain one JS
// object per byte. Keep large, independently owned network buffers intact.
export async function readBlocks(
  response: Response,
  budget: (length: string | null) => ResponseBody,
  // Sees each accepted network block as it arrives, before the body is complete.
  arrived?: (block: Uint8Array<ArrayBuffer>) => void,
) {
  if (!response.body) throw new Error('Empty media response.')
  const reader = response.body.getReader()
  const parts: Uint8Array<ArrayBuffer>[] = []
  let body: ResponseBody | undefined
  try {
    const length = response.headers.get('Content-Length')
    body = budget(length)
    let block = new Uint8Array()
    let used = 0
    while (true) {
      const { done, value } = await reader.read()
      if (done) break
      const count = value.byteLength
      if (!count) continue
      body.accept(count)
      arrived?.(value)
      if (count > block.length - used) {
        if (used) parts.push(block.subarray(0, used))
        used = 0
        // A declared size is only a hint. It may describe compressed data.
        const hint = parts.length ? 0 : Math.min(Number(length), 1024 * 1024)
        if (
          count === value.buffer.byteLength &&
          (count === hint || (count >= 65536 && count > hint))
        ) {
          parts.push(value)
          block = new Uint8Array()
          continue
        }
        block = new Uint8Array(Math.max(count, hint || 65536))
      }
      block.set(value, used)
      used += count
    }
    body.finish()
    if (used) parts.push(block.subarray(0, used))
    return parts
  } finally {
    body?.free()
    await reader.cancel().catch(() => {})
  }
}

export function concatenate(parts: Uint8Array[]) {
  const bytes = new Uint8Array(parts.reduce((n, part) => n + part.length, 0))
  let offset = 0
  for (const part of parts) {
    bytes.set(part, offset)
    offset += part.length
  }
  return bytes
}

// A fresh byte counter starts each attempt at offset zero. Partial data is
// never returned to the WASM reader, even if a response fails mid-transfer.
export async function readRange(
  response: Response,
  request: ByteRead,
  etag: string | undefined,
  result: Uint8Array,
) {
  let body: ResponseBody | undefined
  let reader: ReadableStreamDefaultReader<Uint8Array> | undefined
  try {
    body = request.validate(
      response.status,
      response.headers.get('Content-Range'),
      response.headers.get('Content-Length'),
      etag,
      response.headers.get('ETag'),
    )
    if (!response.body) throw new Error('Missing media range body.')
    reader = response.body.getReader()
    while (true) {
      const { value, done } = await reader.read()
      if (done) break
      result.set(value, body.accept(value.byteLength))
    }
    body.finish()
  } finally {
    body?.free()
    if (reader) await reader.cancel().catch(() => {})
    else await response.body?.cancel().catch(() => {})
  }
}

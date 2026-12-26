/** Why playback failed. Codes are stable. Messages can change between releases.
 *
 * - `network`: the source cannot be reached or the connection was lost
 * - `http`: the server refused a request, see `status`
 * - `timeout`: the source or the decoder took too long
 * - `unsupported`: this browser or XVP cannot play the format
 * - `media`: the file, stream or manifest is damaged or incomplete
 * - `drm`: the key system or a license request failed, or a download would need a license
 * - `live`: a live stream cannot be downloaded
 * - `space`: a download has no room on the disk
 */
export type ErrorCode =
  'network' | 'http' | 'timeout' | 'unsupported' | 'media' | 'drm' | 'live' | 'space'

/** A source that cannot open or go on. Wrong arguments throw a `TypeError` or
 * a `RangeError`, and cancelled work an `AbortError`, as in the web platform. */
export class XvpError extends Error {
  /** Always `XvpError`. It tells the error apart where `instanceof` cannot. */
  override readonly name = 'XvpError'
  /** Why it failed. Go by this and not by `message`, which can change between releases. */
  readonly code: ErrorCode
  /** The HTTP status of a refused request. */
  readonly status?: number
  /** How many seconds the server wants to be left alone, if it says so. */
  readonly retryAfter?: number

  constructor(
    code: ErrorCode,
    message: string,
    { status, retryAfter, cause }: { status?: number; retryAfter?: number; cause?: unknown } = {},
  ) {
    super(message, { cause })
    this.code = code
    this.status = status
    this.retryAfter = retryAfter
  }
}

/** Give a failed source its code. A cancellation stays as it is. */
export function playbackError(reason: unknown, message = 'Cannot play this source.'): Error {
  if (reason instanceof XvpError) return reason
  if (!(reason instanceof Error))
    return playbackError(new Error(typeof reason === 'string' ? reason : message))
  if (reason.name === 'AbortError') return reason
  const { status, retryAfter, lost } = reason as {
    status?: number
    retryAfter?: number
    lost?: boolean
  }
  const code: ErrorCode =
    status !== undefined
      ? 'http'
      : reason.name === 'TimeoutError'
        ? 'timeout'
        : // A failed fetch() rejects with a TypeError.
          lost || reason instanceof TypeError
          ? 'network'
          : // The engine and the readers name a missing capability this way.
            reason.name === 'NotSupportedError' || /\b(un)?support/i.test(reason.message)
            ? 'unsupported'
            : 'media'
  return new XvpError(code, reason.message || message, { status, retryAfter, cause: reason })
}

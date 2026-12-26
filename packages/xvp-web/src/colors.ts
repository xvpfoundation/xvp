// Decoders and WebCodecs use H.273 identifiers. Older engines reject newer
// enum strings, even for an otherwise valid SDR-compatible pixel buffer.
function supportedColor<K extends 'matrix' | 'primaries' | 'transfer'>(
  key: K,
  name: string,
): VideoColorSpaceInit[K] {
  try {
    return new VideoColorSpace({ [key]: name })[key] ?? undefined
  } catch {
    return undefined
  }
}
const standard = { 1: 'bt709', 5: 'bt470bg', 6: 'smpte170m' } as const
const matrices: Record<number, VideoColorSpaceInit['matrix']> = {
  ...standard,
  // The same coefficients as bt470bg, which Firefox draws as BT.709.
  5: 'smpte170m',
  9: supportedColor('matrix', 'bt2020-ncl'),
}
const gamuts: Record<number, VideoColorSpaceInit['primaries']> = {
  ...standard,
  9: supportedColor('primaries', 'bt2020'),
  12: supportedColor('primaries', 'smpte432'),
}
const transfers: Record<number, VideoColorSpaceInit['transfer']> = {
  1: 'bt709',
  6: 'smpte170m',
  8: supportedColor('transfer', 'linear'),
  13: 'iec61966-2-1',
  16: supportedColor('transfer', 'pq'),
  18: supportedColor('transfer', 'hlg'),
}

/** Primaries, transfer and matrix in the numbers of H.273. 2 leaves one open. */
export type ColorNumbers = readonly [primaries: number, transfer: number, matrix: number]

/** What a browser has to know about the colors of a decoded picture. */
export function pictureColors(
  width: number,
  height: number,
  [primaries, transfer, matrix]: ColorNumbers,
  fullRange?: boolean,
): VideoColorSpaceInit {
  return {
    // Browsers assume a large video if nobody names the matrix.
    matrix: matrix === 2 && width < 1280 && height <= 576 ? 'smpte170m' : matrices[matrix],
    fullRange,
    primaries: gamuts[primaries],
    transfer: transfers[transfer],
  }
}
